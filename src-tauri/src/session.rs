//! Account session for the desktop app: Clerk sign-in, per-account profiles and sign-out
//! (TRD §6.2, §6.4). Tokens never leave Rust; the renderer gets an [`AuthView`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::auth::{self, Account, AuthConfig, AuthError, AuthMode, AuthView, TokenStore};
use crate::engine::Engine;
use crate::model::{CmdResult, CommandError, Phase};
use crate::shell::{apply, AppState};

pub const AUTH_EVENT: &str = "auth://state";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Unconfigured,
    SignedOut,
    Pending,
    SignedIn,
    NeedsSignIn,
}

struct Inner {
    status: Status,
    mode: Option<AuthMode>,
    account: Option<Account>,
    message: Option<String>,
}

pub struct Session {
    base: PathBuf,
    config: Result<AuthConfig, AuthError>,
    store: Box<dyn TokenStore>,
    inner: Mutex<Inner>,
    /// Bumped by every start, cancel and sign-out; a flow whose generation is stale is dropped.
    generation: AtomicU64,
    /// Held across every account transition (commit, cancel, sign-out) so they never interleave.
    transition: Mutex<()>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    account: Account,
}

pub fn local_profile(base: &Path) -> PathBuf {
    base.join("profiles").join("local")
}

pub fn account_profile(base: &Path, account_id: &str) -> PathBuf {
    base.join("profiles").join(auth::profile_key(account_id))
}

fn saved_path(base: &Path) -> PathBuf {
    base.join("session.json")
}

/// Written before sign-out cleanup starts and removed when it is done, so a crash or a
/// failed delete is finished on the next launch.
fn cleanup_marker(base: &Path) -> PathBuf {
    base.join("signout-pending.json")
}

fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn remove_dir(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// US-130: removes an account's tokens, saved session and local database from this computer.
/// The marker stays until every step succeeds.
pub fn remove_account_data(
    base: &Path,
    store: &dyn TokenStore,
    account_id: &str,
) -> Result<(), String> {
    finish_sign_out(base, store, account_id, true)
}

/// Signs an account out of this computer: its saved session and tokens are removed, and with
/// `delete_data` its profile database too. Without it, the profile stays in its own folder,
/// unreachable to any other account, until this account signs in again. The intent is recorded
/// first, so a failed step is finished at the next launch.
pub fn finish_sign_out(
    base: &Path,
    store: &dyn TokenStore,
    account_id: &str,
    delete_data: bool,
) -> Result<(), String> {
    record_sign_out_intent(base, account_id, delete_data)?;
    let saved: Option<Saved> = std::fs::read(saved_path(base))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let owned_by_account = match &saved {
        Some(s) => s.account.id == account_id,
        None => true,
    };
    if owned_by_account {
        remove_file(&saved_path(base))?;
    }
    store.delete(account_id).map_err(|e| e.to_string())?;
    crate::calendar::store::clear(&account_profile(base, account_id))?;
    if delete_data {
        remove_dir(&account_profile(base, account_id))?;
    }
    remove_file(&cleanup_marker(base))
}

/// Persists the decision to sign an account out. Once this succeeds the account's profile is
/// never opened again, even if later cleanup steps fail or the app crashes.
pub fn record_sign_out_intent(
    base: &Path,
    account_id: &str,
    delete_data: bool,
) -> Result<(), String> {
    let marker = serde_json::to_vec(&Marker {
        account_id: account_id.to_string(),
        delete_data,
    })
    .map_err(|e| e.to_string())?;
    write_atomic(&cleanup_marker(base), &marker)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Finishes an earlier sign-out whose cleanup didn't complete. Until it does, no new
/// sign-in may start, so the cleanup can never touch a later session's data.
/// Returns whether an unfinished sign-out was found and completed.
pub fn finish_unfinished_cleanup(base: &Path, store: &dyn TokenStore) -> Result<bool, String> {
    let bytes = match std::fs::read(cleanup_marker(base)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let m: Marker = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    finish_sign_out(base, store, &m.account_id, m.delete_data).map(|_| true)
}

#[derive(Serialize, Deserialize)]
struct Marker {
    account_id: String,
    #[serde(default)]
    delete_data: bool,
}

/// P18: switching accounts only with no focus, break or keep/discard question open.
pub fn switch_blocker(phase: &Phase) -> Option<&'static str> {
    match phase {
        Phase::Idle | Phase::BreakOver { .. } | Phase::FocusOver { .. } => None,
        Phase::Focus { .. } => Some("Finish or stop the focus first, then switch accounts."),
        Phase::Break { .. } => Some("Wait for the break to end, then switch accounts."),
        Phase::GapPending { .. } => Some("Answer the keep or discard question first."),
    }
}

impl Session {
    /// Reads the saved account and returns the session plus the profile folder to open.
    pub fn load(
        base: PathBuf,
        config: Result<AuthConfig, AuthError>,
        store: Box<dyn TokenStore>,
    ) -> (Self, PathBuf) {
        let cleanup = finish_unfinished_cleanup(&base, store.as_ref());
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
                let status = if has_tokens && config.is_ok() {
                    Status::SignedIn
                } else {
                    Status::NeedsSignIn
                };
                (status, Some(s.account), dir)
            }
            (None, Ok(_)) => (Status::SignedOut, None, local_profile(&base)),
            (None, Err(_)) => (Status::Unconfigured, None, local_profile(&base)),
        };
        let session = Self {
            base,
            config,
            store,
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
                status: "signedOut",
                mode: None,
                account: None,
                message: None,
            };
        };
        let status = match i.status {
            Status::Unconfigured => "unconfigured",
            Status::SignedOut => "signedOut",
            Status::Pending => "pending",
            Status::SignedIn => "signedIn",
            Status::NeedsSignIn => "needsSignIn",
        };
        let message = match (&i.message, i.status, &self.config) {
            (Some(m), _, _) => Some(m.clone()),
            (None, Status::Unconfigured, Err(e)) => Some(e.to_string()),
            _ => None,
        };
        AuthView {
            status,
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

    /// Marks a sign-in as pending and returns its generation, or the reason it can't start.
    pub fn begin_pending(&self, mode: AuthMode) -> Result<u64, Option<CommandError>> {
        let mut i = self
            .inner
            .lock()
            .map_err(|_| Some(CommandError::Storage("session unavailable".into())))?;
        if i.status == Status::Pending {
            return Err(None);
        }
        if i.status == Status::SignedIn {
            return Err(Some(CommandError::NotAllowed(
                "Sign out first to use another account.".into(),
            )));
        }
        if finish_unfinished_cleanup(&self.base, self.store.as_ref()).is_err() {
            i.message = Some(BLOCKED_BY_CLEANUP.into());
            return Err(Some(CommandError::NotAllowed(BLOCKED_BY_CLEANUP.into())));
        }
        i.status = Status::Pending;
        i.mode = Some(mode);
        i.message = Some("Finish in your browser. This window updates when you're done.".into());
        Ok(self.generation.fetch_add(1, Ordering::SeqCst) + 1)
    }

    fn is_current(&self, gen: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == gen
    }

    /// Stops a pending sign-in. Waits for a commit in progress, so the answer is never wrong:
    /// either the sign-in is cancelled and nothing was stored, or it had already finished.
    pub fn cancel_pending(&self) {
        let _t = self.transition.lock();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.set(|i| {
            if i.status == Status::Pending {
                i.status = self.resting_status(i);
                i.mode = None;
                i.message = Some("Sign-in cancelled.".into());
            }
        });
    }

    /// Stores the tokens and records the session, then switches the live database to the
    /// account's profile as the last step, all under the transition lock and only if this flow
    /// is still current. The account database is never active before the sign-in is saved,
    /// and any failure removes what was saved, so the app is fully signed in or still signed out.
    pub fn commit_sign_in(
        &self,
        gen: u64,
        account: Account,
        tokens: &auth::Tokens,
        activate: &dyn Fn(&Path) -> Result<(), String>,
    ) -> Result<(), AuthError> {
        let _t = self
            .transition
            .lock()
            .map_err(|_| AuthError::Storage("session unavailable".into()))?;
        if !self.is_current(gen) {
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
            i.status = Status::SignedIn;
            i.mode = None;
            i.message = None;
            i.account = Some(account);
        });
        Ok(())
    }

    /// The signed-in account and the generation it belongs to, for background sync.
    pub fn sync_target(&self) -> Option<(u64, Account)> {
        let i = self.inner.lock().ok()?;
        if i.status != Status::SignedIn {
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

    /// Runs `f` only while `account_id` is still the signed-in account of generation `gen`,
    /// holding the transition lock so no sign-in, sign-out or switch can interleave.
    pub fn while_current<T>(&self, gen: u64, account_id: &str, f: impl FnOnce() -> T) -> Option<T> {
        let _t = self.transition.lock().ok()?;
        if !self.is_current(gen) {
            return None;
        }
        {
            let i = self.inner.lock().ok()?;
            if i.status != Status::SignedIn
                || i.account.as_ref().map(|a| a.id.as_str()) != Some(account_id)
            {
                return None;
            }
        }
        Some(f())
    }

    /// The Clerk session ended (revoked, reused or removed): sync pauses, local work stays.
    pub fn end_session(&self, gen: u64, account_id: &str) -> bool {
        self.while_current(gen, account_id, || {
            self.set(|i| {
                i.status = Status::NeedsSignIn;
                i.message = Some(
                    "Your sign-in ended. Sync is paused and your work stays on this computer."
                        .into(),
                );
            });
        })
        .is_some()
    }

    fn resting_status(&self, i: &Inner) -> Status {
        match (&i.account, &self.config) {
            (Some(_), _) => Status::NeedsSignIn,
            (None, Ok(_)) => Status::SignedOut,
            (None, Err(_)) => Status::Unconfigured,
        }
    }
}

const BLOCKED_BY_CLEANUP: &str = "The previous account's data is still being removed from this computer. Restart Work Time, then sign in again.";
const NOT_REVOKED: &str =
    "Your sign-in wasn't revoked at Clerk from here, so it may stay active on the server.";
const FINISHED_AT_LAUNCH: &str = "Finished signing out on this computer. Your sign-in wasn't revoked at Clerk from here, so it may stay active on the server.";
const UNFINISHED_CLEANUP: &str = "Signed out, but cleanup on this computer didn't finish. Work Time finishes it at the next launch.";

fn session(app: &AppHandle) -> tauri::State<'_, Session> {
    app.state::<Session>()
}

pub fn publish(app: &AppHandle) {
    let _ = app.emit(AUTH_EVENT, session(app).view());
}

pub fn switch_blocker_now(app: &AppHandle) -> Option<&'static str> {
    current_blocker(app)
}

fn current_blocker(app: &AppHandle) -> Option<&'static str> {
    let state = app.state::<AppState>();
    let engine = state.engine.lock().ok()?;
    engine.phase().ok().and_then(|p| switch_blocker(&p))
}

/// Swaps the open database for another profile, closing an Outside-cycle gap first.
fn switch_profile(app: &AppHandle, dir: &Path) -> CmdResult<()> {
    std::fs::create_dir_all(dir).map_err(|e| CommandError::Storage(e.to_string()))?;
    let state = app.state::<AppState>();
    let now = state.clock.now();
    {
        let mut engine = state
            .engine
            .lock()
            .map_err(|_| CommandError::Storage("engine unavailable".into()))?;
        if let Some(msg) = switch_blocker(&engine.phase()?) {
            return Err(CommandError::NotAllowed(msg.into()));
        }
        engine.confirm_quit(now)?;
        let mut next = Engine::open(&dir.join("work-time.db"), now)?;
        next.launch(now)?;
        *engine = next;
    }
    Ok(())
}

fn refresh(app: &AppHandle) {
    let _ = apply(app, |_, _| Ok(Vec::new()));
}

#[cfg(feature = "e2e-clock")]
pub(crate) fn open_browser(app: &AppHandle, url: &str) -> Result<(), AuthError> {
    if std::env::var_os("WORK_TIME_E2E_FAKE_BROWSER").is_some() {
        let url = url.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            let _ = ureq::get(&url).call();
        });
        return Ok(());
    }
    open_system_browser(app, url)
}

#[cfg(not(feature = "e2e-clock"))]
pub(crate) fn open_browser(app: &AppHandle, url: &str) -> Result<(), AuthError> {
    open_system_browser(app, url)
}

fn open_system_browser(app: &AppHandle, url: &str) -> Result<(), AuthError> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| AuthError::Network(format!("couldn't open the browser ({e})")))
}

pub fn start(app: &AppHandle, mode: AuthMode) -> CmdResult<AuthView> {
    let s = session(app);
    let config = match &s.config {
        Ok(c) => c.clone(),
        Err(e) => {
            let msg = e.to_string();
            s.set(|i| i.message = Some(msg));
            publish(app);
            return Ok(s.view());
        }
    };
    if let Some(msg) = current_blocker(app) {
        return Err(CommandError::NotAllowed(msg.into()));
    }
    let gen = match s.begin_pending(mode) {
        Ok(gen) => gen,
        Err(None) => return Ok(s.view()),
        Err(Some(e)) => return Err(e),
    };
    publish(app);
    let worker = app.clone();
    std::thread::spawn(move || {
        let result = run_flow(&worker, &config, mode, gen);
        let s = session(&worker);
        if result.is_ok() {
            refresh(&worker);
            publish(&worker);
            crate::calendar::commands::publish(&worker);
            crate::sync::app::kick(&worker);
            return;
        }
        let _t = s.transition.lock();
        if !s.is_current(gen) {
            return;
        }
        if let Err(e) = result {
            s.set(|i| {
                i.status = s.resting_status(i);
                i.mode = None;
                i.message = Some(e.to_string());
            });
        }
        publish(&worker);
    });
    Ok(session(app).view())
}

fn run_flow(
    app: &AppHandle,
    config: &AuthConfig,
    mode: AuthMode,
    gen: u64,
) -> Result<(), AuthError> {
    let s = session(app);
    let stale = || !s.is_current(gen);
    let disc = auth::discover(config)?;
    let pending = auth::begin(config, &disc, mode)?;
    if stale() {
        return Err(AuthError::Cancelled);
    }
    open_browser(app, pending.browser_url.as_str())?;
    let code = pending.wait(&stale, auth::LOGIN_TIMEOUT)?;
    if stale() {
        return Err(AuthError::Cancelled);
    }
    let now = app.state::<AppState>().clock.now();
    let (tokens, account) = auth::exchange(config, &disc, &pending, &code, now)?;
    if stale() {
        return Err(AuthError::Cancelled);
    }
    if let Some(msg) = current_blocker(app) {
        return Err(AuthError::Busy(format!(
            "Signed in, but not switched: {msg} Then sign in again."
        )));
    }
    s.commit_sign_in(gen, account, &tokens, &|dir| {
        switch_profile(app, dir).map_err(|e| e.to_string())
    })
}

pub fn cancel(app: &AppHandle) -> AuthView {
    let s = session(app);
    s.cancel_pending();
    publish(app);
    s.view()
}

/// US-130: the account's tokens, session and local data leave this computer at once; the
/// server-side revoke is best effort afterwards. A failed or interrupted cleanup is finished
/// at the next launch.
pub fn sign_out(app: &AppHandle, delete_data: bool) -> CmdResult<AuthView> {
    sign_out_as(app, delete_data, None)
}

const ACCOUNT_DELETED: &str = "Your account's data was deleted from the sync service and this computer, and you're signed out.";

/// After the service deleted the account: removes this computer's copy like a delete-and-sign-
/// out, but only while the same account, in the same session the deletion was confirmed in, is
/// still the one held here.
pub fn sign_out_after_account_delete(
    app: &AppHandle,
    account_id: &str,
    gen: u64,
) -> CmdResult<AuthView> {
    if let Some(msg) = current_blocker(app) {
        return Err(CommandError::NotAllowed(format!(
            "Your account's data was deleted from the sync service. {msg} Then use Delete this computer's copy."
        )));
    }
    sign_out_as(app, true, Some((account_id, gen, ACCOUNT_DELETED)))
}

/// Keeps the session and says why this computer's copy stayed, after the service deleted the
/// account while the copy here changed.
pub fn note_after_account_delete(
    app: &AppHandle,
    gen: u64,
    account_id: &str,
    message: &str,
) -> bool {
    let s = session(app);
    s.while_current(gen, account_id, || {
        s.set(|i| i.message = Some(message.to_string()))
    })
    .is_some()
}

fn sign_out_as(
    app: &AppHandle,
    delete_data: bool,
    deleted_account: Option<(&str, u64, &str)>,
) -> CmdResult<AuthView> {
    if let Some(msg) = current_blocker(app) {
        return Err(CommandError::NotAllowed(msg.into()));
    }
    let s = session(app);
    let calendar_revoke;
    {
        let _t = s
            .transition
            .lock()
            .map_err(|_| CommandError::Storage("session unavailable".into()))?;
        let account = s.inner.lock().ok().and_then(|i| i.account.clone());
        let Some(account) = account else {
            return Ok(s.view());
        };
        // Never clean up a session that moved on while the deletion was in flight.
        if deleted_account.is_some_and(|(id, gen, _)| id != account.id || !s.is_current(gen)) {
            return Ok(s.view());
        }
        calendar_revoke = crate::calendar::commands::forget_for_sign_out(
            app,
            &account_profile(&s.base, &account.id),
        )
        .map_err(|e| {
            CommandError::Storage(format!(
                "Couldn't remove Google Calendar access from this computer, so you're still signed in ({e})."
            ))
        })?;
        record_sign_out_intent(&s.base, &account.id, delete_data).map_err(|e| {
            CommandError::Storage(format!("Couldn't sign out, nothing was changed ({e})."))
        })?;
        if let Err(e) = switch_profile(app, &local_profile(&s.base)) {
            let _ = remove_file(&cleanup_marker(&s.base));
            return Err(e);
        }
        s.generation.fetch_add(1, Ordering::SeqCst);
        let tokens = s.store.load(&account.id).ok().flatten();
        let cleaned = finish_sign_out(&s.base, s.store.as_ref(), &account.id, delete_data);
        let revoking = tokens.is_some() && s.config.is_ok();
        let done = match (cleaned, deleted_account) {
            (Ok(()), Some((_, _, msg))) => msg,
            (Ok(()), None) if delete_data => "Signed out. This account's data was deleted from this computer.",
            (Ok(()), None) => "Signed out. This account's to-dos stay on this computer, separate from other accounts, for when you sign in again.",
            (Err(_), _) => UNFINISHED_CLEANUP,
        };
        let done = done.to_string();
        let message = if revoking {
            done.clone()
        } else {
            format!("{done} {NOT_REVOKED}")
        };
        s.set(|i| {
            i.account = None;
            i.status = s.resting_status(i);
            i.mode = None;
            i.message = Some(message);
        });
        let gen = s.generation.load(Ordering::SeqCst);
        if let (Some(tokens), Ok(config)) = (tokens, s.config.clone()) {
            let app = app.clone();
            std::thread::spawn(move || {
                let revoked =
                    auth::discover(&config).and_then(|d| auth::revoke(&config, &d, &tokens));
                let s = session(&app);
                if !s.is_current(gen) || revoked.is_ok() {
                    return;
                }
                s.set(|i| {
                    i.message = Some(format!(
                        "{done} Couldn't reach Clerk, so your sign-in may stay active on the server."
                    ))
                });
                publish(&app);
            });
        }
    }
    refresh(app);
    publish(app);
    crate::calendar::commands::publish(app);
    crate::calendar::commands::revoke_after_sign_out(app, calendar_revoke);
    crate::sync::app::kick(app);
    Ok(s.view())
}
