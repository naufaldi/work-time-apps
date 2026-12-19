//! The account session on this computer: the saved account, the browser sign-in's generation,
//! the commit that switches to the account's profile, and sign-out (TRD §6.2, §6.4). Tokens
//! never leave this module and the token store; the window gets an [`AuthView`].
//!
//! Where profiles live and the sign-out cleanup are `work_time_core::profile`'s, and the engine
//! owner is reached only through the `activate` callback the caller passes.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use work_time_core::model::CommandError;
use work_time_core::profile::{self, Cleanup};

use super::auth::{
    self, Account, AuthConfig, AuthError, AuthMode, AuthStatus, AuthView, TokenStore,
};

pub use work_time_core::profile::{account_profile, local_profile, switch_blocker};

/// Removes an account's data held by another adapter (Calendar) from its profile folder.
pub type Forget = dyn Fn(&Path) -> Result<(), String> + Send + Sync;

struct Inner {
    status: AuthStatus,
    mode: Option<AuthMode>,
    account: Option<Account>,
    message: Option<String>,
}

pub struct Session {
    base: PathBuf,
    config: Result<AuthConfig, AuthError>,
    store: Box<dyn TokenStore>,
    forget: Box<Forget>,
    inner: Mutex<Inner>,
    /// Bumped by every start, cancel and sign-out; a flow whose generation is stale is dropped.
    generation: AtomicU64,
    /// Held across every account transition (commit, cancel, sign-out) so they never interleave.
    transition: Mutex<()>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    account: Account,
    issuer: Option<String>,
}

/// Same file `work_time_core::profile` reads when it cleans up.
fn saved_path(base: &Path) -> PathBuf {
    base.join("session.json")
}

/// Same marker `work_time_core::profile::record_sign_out_intent` writes.
fn cleanup_marker(base: &Path) -> PathBuf {
    base.join("signout-pending.json")
}

fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The token store seen through the core crate's cleanup, which only ever deletes.
struct Tokens<'a>(&'a dyn TokenStore);

impl profile::TokenStore for Tokens<'_> {
    fn delete(&self, account_id: &str) -> Result<(), String> {
        self.0.delete(account_id).map_err(|e| e.to_string())
    }
}

/// US-130: removes an account's tokens, saved session and local database from this computer.
/// The marker stays until every step succeeds.
pub fn remove_account_data(
    base: &Path,
    store: &dyn TokenStore,
    forget: &Forget,
    account_id: &str,
) -> Result<(), String> {
    finish_sign_out(base, store, forget, account_id, true)
}

/// Signs an account out of this computer: its saved session, tokens and Calendar data are
/// removed, and with `delete_data` its profile database too.
pub fn finish_sign_out(
    base: &Path,
    store: &dyn TokenStore,
    forget: &Forget,
    account_id: &str,
    delete_data: bool,
) -> Result<(), String> {
    let cleanup = Cleanup {
        tokens: &Tokens(store),
        forget,
    };
    profile::finish_sign_out(base, &cleanup, account_id, delete_data)
}

/// Finishes an earlier sign-out whose cleanup didn't complete. Until it does, no new sign-in
/// may start. Returns whether an unfinished sign-out was found and completed.
pub fn finish_unfinished_cleanup(
    base: &Path,
    store: &dyn TokenStore,
    forget: &Forget,
) -> Result<bool, String> {
    let cleanup = Cleanup {
        tokens: &Tokens(store),
        forget,
    };
    profile::finish_unfinished_cleanup(base, &cleanup)
}

pub const BLOCKED_BY_CLEANUP: &str = "The previous account's data is still being removed from this computer. Restart Work Time, then sign in again.";
pub const NOT_REVOKED: &str =
    "Your sign-in wasn't revoked at Clerk from here, so it may stay active on the server.";
pub const FINISHED_AT_LAUNCH: &str = "Finished signing out on this computer. Your sign-in wasn't revoked at Clerk from here, so it may stay active on the server.";
pub const UNFINISHED_CLEANUP: &str = "Signed out, but cleanup on this computer didn't finish. Work Time finishes it at the next launch.";
pub const SESSION_ENDED: &str =
    "Your sign-in ended. Sync is paused and your work stays on this computer.";
pub const FINISH_IN_BROWSER: &str = "Finish in your browser. This window updates when you're done.";

/// What a sign-out did, for the message the panel shows.
pub struct SignedOut {
    pub done: String,
    /// The tokens to revoke at Clerk afterwards, best effort.
    pub revoke: Option<auth::Tokens>,
    /// The generation the sign-out moved to.
    pub generation: u64,
}

impl Session {
    /// Finishes any unfinished sign-out, reads the saved account, and returns the session plus
    /// the profile folder the engine owner opens at launch.
    pub fn load(
        base: PathBuf,
        config: Result<AuthConfig, AuthError>,
        store: Box<dyn TokenStore>,
        forget: Box<Forget>,
    ) -> (Self, PathBuf) {
        let cleanup = finish_unfinished_cleanup(&base, store.as_ref(), forget.as_ref());
        let message = match &cleanup {
            Err(_) => Some(UNFINISHED_CLEANUP.to_string()),
            Ok(true) => Some(FINISHED_AT_LAUNCH.to_string()),
            Ok(false) => None,
        };
        // While a sign-out is unfinished, no saved account is opened: the app starts local.
        let saved: Option<Saved> = cleanup
            .ok()
            .and_then(|_| std::fs::read(saved_path(&base)).ok())
            .and_then(|b| serde_json::from_slice(&b).ok());
        let (status, account, dir) = match (saved, &config) {
            (Some(s), _) => {
                let has_tokens = matches!(store.load(&s.account.id), Ok(Some(_)));
                let dir = account_profile(&base, &s.account.id);
                let same_issuer = config
                    .as_ref()
                    .is_ok_and(|cfg| s.issuer.as_deref() == Some(cfg.issuer.as_str()));
                let status = if has_tokens && same_issuer {
                    AuthStatus::SignedIn
                } else {
                    AuthStatus::NeedsSignIn
                };
                (status, Some(s.account), dir)
            }
            (None, Ok(_)) => (AuthStatus::SignedOut, None, local_profile(&base)),
            (None, Err(_)) => (AuthStatus::Unconfigured, None, local_profile(&base)),
        };
        let session = Self {
            base,
            config,
            store,
            forget,
            inner: Mutex::new(Inner {
                status,
                mode: None,
                account,
                message,
            }),
            generation: AtomicU64::new(0),
            transition: Mutex::new(()),
        };
        (session, dir)
    }

    pub fn view(&self) -> AuthView {
        let Ok(i) = self.inner.lock() else {
            return AuthView {
                status: AuthStatus::SignedOut,
                mode: None,
                account: None,
                message: None,
            };
        };
        let message = match (&i.message, i.status, &self.config) {
            (Some(m), _, _) => Some(m.clone()),
            (None, AuthStatus::Unconfigured, Err(e)) => Some(e.to_string()),
            _ => None,
        };
        AuthView {
            status: i.status,
            mode: i.mode,
            account: i.account.clone(),
            message,
        }
    }

    /// The profile folder the timer engine has open: the account's while one is held,
    /// otherwise this computer's signed-out profile.
    pub fn active_profile_dir(&self) -> PathBuf {
        match self.inner.lock().ok().and_then(|i| i.account.clone()) {
            Some(a) => account_profile(&self.base, &a.id),
            None => local_profile(&self.base),
        }
    }

    fn set(&self, f: impl FnOnce(&mut Inner)) {
        if let Ok(mut i) = self.inner.lock() {
            f(&mut i);
        }
    }

    /// Shows a message without changing the session.
    pub fn note(&self, message: String) {
        self.set(|i| i.message = Some(message));
    }

    /// Marks a sign-in as pending and returns its generation, or the reason it can't start
    /// (`None`: one is already pending).
    pub fn begin_pending(&self, mode: AuthMode) -> Result<u64, Option<CommandError>> {
        let mut i = self
            .inner
            .lock()
            .map_err(|_| Some(CommandError::Storage("session unavailable".into())))?;
        if i.status == AuthStatus::Pending {
            return Err(None);
        }
        if i.status == AuthStatus::SignedIn {
            return Err(Some(CommandError::NotAllowed(
                "Sign out first to use another account.".into(),
            )));
        }
        if finish_unfinished_cleanup(&self.base, self.store.as_ref(), self.forget.as_ref()).is_err()
        {
            i.message = Some(BLOCKED_BY_CLEANUP.into());
            return Err(Some(CommandError::NotAllowed(BLOCKED_BY_CLEANUP.into())));
        }
        i.status = AuthStatus::Pending;
        i.mode = Some(mode);
        i.message = Some(FINISH_IN_BROWSER.into());
        Ok(self.generation.fetch_add(1, Ordering::SeqCst) + 1)
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Stops a pending sign-in. Waits for a commit in progress, so the answer is never wrong:
    /// either the sign-in is cancelled and nothing was stored, or it had already finished.
    pub fn cancel_pending(&self) {
        self.end_pending("Sign-in cancelled.".into());
    }

    /// Ends a pending sign-in with `message`, like a cancel.
    pub fn end_pending(&self, message: String) {
        let _t = self.transition.lock();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.set(|i| {
            if i.status == AuthStatus::Pending {
                i.status = self.resting_status(i);
                i.mode = None;
                i.message = Some(message);
            }
        });
    }

    /// Sign-in `generation` can't go on (its browser didn't open): unless it already finished
    /// or moved on, it stops being current, so its listener can't commit later, and the
    /// panel returns to rest with `message`. Returns whether it ended the flow.
    pub fn abandon_flow(&self, generation: u64, message: String) -> bool {
        let _t = self.transition.lock();
        let pending = self
            .inner
            .lock()
            .is_ok_and(|i| i.status == AuthStatus::Pending);
        if !self.is_current(generation) || !pending {
            return false;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.set(|i| {
            i.status = self.resting_status(i);
            i.mode = None;
            i.message = Some(message);
        });
        true
    }

    /// A flow of `generation` failed: back to the resting state with its message, unless a
    /// newer flow, cancel or sign-out moved on meanwhile.
    pub fn fail_flow(&self, generation: u64, error: &AuthError) {
        let _t = self.transition.lock();
        if !self.is_current(generation) {
            return;
        }
        self.set(|i| {
            i.status = self.resting_status(i);
            i.mode = None;
            i.message = Some(error.to_string());
        });
    }

    /// Stores the tokens and records the session, then switches the live database to the
    /// account's profile as the last step, all under the transition lock and only if this flow
    /// is still current. The account database is never active before the sign-in is saved,
    /// and any failure removes what was saved, so the app is fully signed in or still signed out.
    pub fn commit_sign_in(
        &self,
        generation: u64,
        account: Account,
        tokens: &auth::Tokens,
        activate: &dyn Fn(&Path) -> Result<(), String>,
    ) -> Result<(), AuthError> {
        let _t = self
            .transition
            .lock()
            .map_err(|_| AuthError::Storage("session unavailable".into()))?;
        if !self.is_current(generation) {
            return Err(AuthError::Cancelled);
        }
        let held = self.inner.lock().ok().and_then(|i| i.account.clone());
        if let Some(held) = held.filter(|h| h.id != account.id) {
            let who = held
                .email
                .or(held.name)
                .unwrap_or_else(|| "another account".into());
            return Err(AuthError::Busy(format!(
                "This computer still holds {who}'s data. Sign in as {who}, or sign out of it first."
            )));
        }
        let prior_tokens = self.store.load(&account.id).ok().flatten();
        let prior_session = std::fs::read(saved_path(&self.base)).ok();
        self.store.save(&account.id, tokens)?;
        let undo = || {
            let _ = match &prior_tokens {
                Some(t) => self.store.save(&account.id, t),
                None => self.store.delete(&account.id),
            };
            let _ = match &prior_session {
                Some(b) => write_atomic(&saved_path(&self.base), b),
                None => remove_file(&saved_path(&self.base)),
            };
        };
        let saved = serde_json::to_vec(&Saved {
            account: account.clone(),
            issuer: self.config.as_ref().ok().map(|cfg| cfg.issuer.to_string()),
        })
        .map_err(|e| e.to_string())
        .and_then(|b| write_atomic(&saved_path(&self.base), &b));
        if let Err(e) = saved {
            undo();
            return Err(AuthError::Storage(e));
        }
        if let Err(e) = activate(&account_profile(&self.base, &account.id)) {
            undo();
            return Err(AuthError::Busy(e));
        }
        self.set(|i| {
            i.status = AuthStatus::SignedIn;
            i.mode = None;
            i.message = None;
            i.account = Some(account);
        });
        Ok(())
    }

    /// The signed-in account and the generation it belongs to, for background sync.
    pub fn sync_target(&self) -> Option<(u64, Account)> {
        let i = self.inner.lock().ok()?;
        if i.status != AuthStatus::SignedIn {
            return None;
        }
        let account = i.account.clone()?;
        Some((self.generation.load(Ordering::SeqCst), account))
    }

    /// Runs `f` with the account this computer holds (signed in or needing sign-in), under the
    /// transition lock so its profile can't be removed meanwhile.
    pub fn with_held_account<T>(&self, f: impl FnOnce(&Account) -> T) -> Option<T> {
        let _t = self.transition.lock().ok()?;
        let account = self.inner.lock().ok()?.account.clone()?;
        Some(f(&account))
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn auth_config(&self) -> Result<AuthConfig, AuthError> {
        self.config.clone()
    }

    pub fn save_tokens(&self, account_id: &str, tokens: &auth::Tokens) -> Result<(), AuthError> {
        self.store.save(account_id, tokens)
    }

    pub fn load_tokens(&self, account_id: &str) -> Option<auth::Tokens> {
        self.store.load(account_id).ok().flatten()
    }

    /// Runs `f` only while `account_id` is still the signed-in account of `generation`,
    /// holding the transition lock so no sign-in, sign-out or switch can interleave.
    pub fn while_current<T>(
        &self,
        generation: u64,
        account_id: &str,
        f: impl FnOnce() -> T,
    ) -> Option<T> {
        let _t = self.transition.lock().ok()?;
        if !self.is_current(generation) {
            return None;
        }
        {
            let i = self.inner.lock().ok()?;
            if i.status != AuthStatus::SignedIn
                || i.account.as_ref().map(|a| a.id.as_str()) != Some(account_id)
            {
                return None;
            }
        }
        Some(f())
    }

    /// The Clerk session ended (revoked, reused or removed): sync pauses, local work stays.
    pub fn end_session(&self, generation: u64, account_id: &str) -> bool {
        self.while_current(generation, account_id, || {
            self.set(|i| {
                i.status = AuthStatus::NeedsSignIn;
                i.message = Some(SESSION_ENDED.into());
            });
        })
        .is_some()
    }

    /// Keeps the session and says why, while `account_id` of `generation` is still current.
    pub fn note_while_current(&self, generation: u64, account_id: &str, message: &str) -> bool {
        self.while_current(generation, account_id, || {
            self.set(|i| i.message = Some(message.to_string()))
        })
        .is_some()
    }

    fn resting_status(&self, i: &Inner) -> AuthStatus {
        match (&i.account, &self.config) {
            (Some(_), _) => AuthStatus::NeedsSignIn,
            (None, Ok(_)) => AuthStatus::SignedOut,
            (None, Err(_)) => AuthStatus::Unconfigured,
        }
    }

    /// US-130: signs the held account out of this computer. `before` runs first under the
    /// transition lock (Calendar forgets its grant); then the intent is recorded, the engine
    /// owner switches to the signed-out profile (`activate`), and the cleanup runs. With
    /// `only` set, nothing happens unless that account of that generation is still held.
    /// `check` runs under the same lock with the held profile, so a confirmed count is
    /// revalidated where no merge, sync write or sign-in can interleave; its error stops the
    /// sign-out with nothing changed.
    /// `Ok(None)`: no account was held, or it moved on.
    pub fn sign_out<T>(
        &self,
        delete_data: bool,
        only: Option<(&str, u64)>,
        check: impl FnOnce(&Path) -> Result<(), CommandError>,
        before: impl FnOnce(&Path) -> Result<T, String>,
        activate: &dyn Fn(&Path) -> Result<(), CommandError>,
    ) -> Result<Option<(SignedOut, T)>, CommandError> {
        let _t = self
            .transition
            .lock()
            .map_err(|_| CommandError::Storage("session unavailable".into()))?;
        let account = self.inner.lock().ok().and_then(|i| i.account.clone());
        let Some(account) = account else {
            return Ok(None);
        };
        // Never clean up a session that moved on while the deletion was in flight.
        if only.is_some_and(|(id, g)| id != account.id || !self.is_current(g)) {
            return Ok(None);
        }
        let profile_dir = account_profile(&self.base, &account.id);
        check(&profile_dir)?;
        let before = before(&profile_dir).map_err(|e| {
            CommandError::Storage(format!(
                "Couldn't remove Google Calendar access from this computer, so you're still signed in ({e})."
            ))
        })?;
        profile::record_sign_out_intent(&self.base, &account.id, delete_data).map_err(|e| {
            CommandError::Storage(format!("Couldn't sign out, nothing was changed ({e})."))
        })?;
        if let Err(e) = activate(&local_profile(&self.base)) {
            let _ = remove_file(&cleanup_marker(&self.base));
            return Err(e);
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        let revoke = self
            .sync_target()
            .and_then(|_| self.load_tokens(&account.id));
        let cleaned = finish_sign_out(
            &self.base,
            self.store.as_ref(),
            self.forget.as_ref(),
            &account.id,
            delete_data,
        );
        let done = match cleaned {
            Ok(()) if only.is_some() => ACCOUNT_DELETED,
            Ok(()) if delete_data => {
                "Signed out. This account's data was deleted from this computer."
            }
            Ok(()) => {
                "Signed out. This account's to-dos stay on this computer, separate from other accounts, for when you sign in again."
            }
            Err(_) => UNFINISHED_CLEANUP,
        }
        .to_string();
        let message = if revoke.is_some() {
            done.clone()
        } else {
            format!("{done} {NOT_REVOKED}")
        };
        self.set(|i| {
            i.account = None;
            i.status = self.resting_status(i);
            i.mode = None;
            i.message = Some(message);
        });
        Ok(Some((
            SignedOut {
                done,
                revoke,
                generation: self.generation(),
            },
            before,
        )))
    }
}

pub const ACCOUNT_DELETED: &str = "Your account's data was deleted from the sync service and this computer, and you're signed out.";
