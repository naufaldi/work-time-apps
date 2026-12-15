//! Binds sync to the running app: the background worker, the signed-in session and the
//! renderer events.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use rusqlite::Connection;
use tauri::{AppHandle, Emitter, Manager};

use super::store::{self, StoreResult};
use super::{
    delete_account, due, merge_offer, record, retarget, run_cycle, set_offer, set_pending,
    set_syncing, CycleError, Host, HttpTransport, SyncState, SyncView, SYNC_EVENT,
};
use crate::auth::{self, AuthError, Tokens};
use crate::model::{CmdResult, CommandError};
use crate::session::{account_profile, local_profile, Session};
use crate::shell::{apply, clock_now, AppState};

const NOT_SET_UP: &str = "Sync isn't set up in this build yet. Your work stays on this computer.";

struct AppHost<'a> {
    session: &'a Session,
    generation: u64,
    account_id: String,
    db: PathBuf,
    now: i64,
}

impl Host for AppHost<'_> {
    fn account_id(&self) -> &str {
        &self.account_id
    }

    fn tokens(&self) -> Option<Tokens> {
        self.session.load_tokens(&self.account_id)
    }

    fn refresh(&self, tokens: &Tokens) -> Option<Result<Tokens, AuthError>> {
        self.session
            .while_current(self.generation, &self.account_id, || ())?;
        let Some(rt) = tokens.refresh_token.as_deref() else {
            return Some(Err(AuthError::SessionEnded));
        };
        let renewed = self.session.auth_config().and_then(|cfg| {
            let disc = auth::discover(&cfg)?;
            auth::refresh(&cfg, &disc, rt, self.now)
        });
        match renewed {
            Ok(t) => self
                .session
                .while_current(self.generation, &self.account_id, || {
                    self.session.save_tokens(&self.account_id, &t).map(|_| t)
                }),
            Err(e) => Some(Err(e)),
        }
    }

    fn with_db<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> StoreResult<T>,
    ) -> Option<StoreResult<T>> {
        self.session
            .while_current(self.generation, &self.account_id, || {
                let mut conn = store::open(&self.db)?;
                f(&mut conn)
            })
    }
}

fn state(app: &AppHandle) -> tauri::State<'_, SyncState> {
    app.state::<SyncState>()
}

pub fn publish(app: &AppHandle) {
    let _ = app.emit(SYNC_EVENT, state(app).view());
}

/// Wakes the worker right away, for example after a sign-in or sign-out.
pub fn kick(app: &AppHandle) {
    if let Some(s) = app.try_state::<SyncState>() {
        s.kick(true);
    }
}

fn host<'a>(
    app: &'a AppHandle,
    session: &'a Session,
    generation: u64,
    account_id: String,
) -> AppHost<'a> {
    let db = account_profile(session.base(), &account_id).join("work-time.db");
    AppHost {
        session,
        generation,
        account_id,
        db,
        now: clock_now(app),
    }
}

/// One worker step: follow the session, keep the view current, and sync when due.
fn step(app: &AppHandle) {
    let session = app.state::<Session>();
    let sync = state(app);
    if sync.deleting() {
        // An account deletion is in flight: nothing may change this profile until the
        // service answers.
        return;
    }
    let before = sync.view();
    let Some((gen, account)) = session.sync_target() else {
        let status = session.view().status;
        let (st, msg) = match status {
            "needsSignIn" => ("needsSignIn", None),
            _ => ("off", None),
        };
        retarget(&sync, None, st, msg);
        if let Some(p) = held_pending(&session) {
            if let Ok(mut i) = sync.inner.lock() {
                i.view.pending = p;
            }
        }
        if sync.view() != before {
            publish(app);
        }
        return;
    };
    let host = host(app, &session, gen, account.id.clone());
    if retarget(&sync, Some(gen), "syncing", None) {
        let local = local_profile(session.base()).join("work-time.db");
        if let Some(Ok(offer)) = host.with_db(|c| merge_offer(&local, c)) {
            set_offer(&sync, gen, offer);
        }
    }
    let config = match sync.config() {
        Ok(Some(c)) => c.clone(),
        other => {
            let msg = match other {
                Err(e) => e.clone(),
                _ => NOT_SET_UP.to_string(),
            };
            if let Ok(mut i) = sync.inner.lock() {
                i.view.state = "unconfigured";
                i.view.message = Some(msg);
            }
            if let Some(Ok(p)) = host.with_db(|c| store::pending(c)) {
                set_pending(&sync, gen, p);
                if let Ok(mut i) = sync.inner.lock() {
                    i.view.state = "unconfigured";
                }
            }
            if sync.view() != before {
                publish(app);
            }
            return;
        }
    };
    let pending = match host.with_db(|c| store::pending(c)) {
        Some(Ok(p)) => p,
        _ => return,
    };
    set_pending(&sync, gen, pending);
    let now = host.now;
    let Some(pull) = due(&sync, now, pending > 0) else {
        if sync.view() != before {
            publish(app);
        }
        return;
    };
    set_syncing(&sync, gen);
    publish(app);
    let result = run_cycle(&host, &HttpTransport::new(&config), pull, now);
    if matches!(result, Err(CycleError::NeedsSignIn)) && session.end_session(gen, &account.id) {
        crate::session::publish(app);
    }
    record(&sync, gen, now, pull, &result);
    publish(app);
    if matches!(&result, Ok(r) if r.applied > 0) {
        let _ = apply(app, |_, _| Ok(Vec::new()));
    }
}

pub fn start_worker(app: AppHandle) {
    std::thread::spawn(move || loop {
        super::wait(&state(&app));
        if app.state::<AppState>().exiting.load(Ordering::SeqCst) {
            break;
        }
        step(&app);
    });
}

/// Unsynced changes in the profile this computer holds, counted now rather than at the last
/// worker tick, so a destructive confirmation never relies on a stale count.
fn held_pending(session: &Session) -> Option<i64> {
    session
        .with_held_account(|a| {
            let db = account_profile(session.base(), &a.id).join("work-time.db");
            if !db.exists() {
                return Some(0);
            }
            store::open(&db).and_then(|c| store::pending(&c)).ok()
        })
        .flatten()
}

pub fn view(app: &AppHandle) -> SyncView {
    let mut v = state(app).view();
    if let Some(p) = held_pending(&app.state::<Session>()) {
        v.pending = p;
    }
    v
}

pub fn sync_now(app: &AppHandle) -> SyncView {
    state(app).kick(true);
    view(app)
}

/// P13: moves this computer's signed-out work into the signed-in account, or keeps it apart.
pub fn merge_local(app: &AppHandle, accept: bool) -> CmdResult<SyncView> {
    let session = app.state::<Session>();
    let Some((gen, account)) = session.sync_target() else {
        return Err(CommandError::NotAllowed("Sign in first.".into()));
    };
    if state(app).deleting() {
        return Err(CommandError::NotAllowed(
            "Wait for the account deletion to finish.".into(),
        ));
    }
    if state(app).view().state == "deleted" {
        return Err(CommandError::NotAllowed(
            "This account was deleted, so nothing can move into it.".into(),
        ));
    }
    let local = local_profile(session.base()).join("work-time.db");
    let host = host(app, &session, gen, account.id);
    let done = host.with_db(|c| {
        if accept {
            store::move_local_into(c, &local).map(|_| ())
        } else {
            store::decline_merge(c)
        }
    });
    match done {
        None => {
            return Err(CommandError::NotAllowed(
                "The account changed. Try again.".into(),
            ))
        }
        Some(Err(e)) => return Err(CommandError::Storage(e.to_string())),
        Some(Ok(())) => {}
    }
    set_offer(&state(app), gen, None);
    let _ = apply(app, |_, _| Ok(Vec::new()));
    state(app).kick(true);
    publish(app);
    Ok(view(app))
}

const NOTHING_DELETED: &str = "Nothing was deleted.";
const KEPT_COPY: &str = "Your account's data was deleted from the sync service. New work was added here meanwhile, so this computer's copy was kept: export it (JSON), then delete this computer's copy.";

/// Marks the account deletion as in flight for as long as the command runs, so the worker
/// and a merge can't change this profile while the service decides.
struct Deleting(AppHandle);

impl Deleting {
    fn start(app: &AppHandle) -> Self {
        state(app).set_deleting(true);
        Self(app.clone())
    }
}

impl Drop for Deleting {
    fn drop(&mut self) {
        state(&self.0).set_deleting(false);
    }
}

/// US-131: deletes the signed-in account's data on the sync service, then removes this
/// computer's copy and signs out. If the service can't confirm the deletion, nothing changes
/// here. If another computer already deleted it, this computer's copy is removed the same way.
/// `confirmed_pending` is the unsynced count the person was shown; if this computer no longer
/// holds exactly that, nothing is sent.
pub fn delete_account_everywhere(
    app: &AppHandle,
    confirmed_pending: i64,
) -> CmdResult<crate::auth::AuthView> {
    let session = app.state::<Session>();
    let Some((gen, account)) = session.sync_target() else {
        return Err(CommandError::NotAllowed(
            "Sign in to delete your account. Nothing was deleted.".into(),
        ));
    };
    let config = match state(app).config() {
        Ok(Some(c)) => c.clone(),
        _ => {
            return Err(CommandError::NotAllowed(
                "Sync isn't set up, so there's no account data on a server. To remove what's on this computer, use Delete this computer's copy.".into(),
            ))
        }
    };
    if let Some(msg) = crate::session::switch_blocker_now(app) {
        return Err(CommandError::NotAllowed(format!("{msg} {NOTHING_DELETED}")));
    }
    let host = host(app, &session, gen, account.id.clone());
    // Fail closed: the count the person confirmed must still be the count on this computer,
    // and the session must still be the one they confirmed in.
    match host.with_db(|c| store::pending(c)) {
        Some(Ok(p)) if p == confirmed_pending => {}
        _ => {
            return Err(CommandError::NotAllowed(
                "Something changed on this computer since you confirmed. Review and confirm again. Nothing was deleted.".into(),
            ))
        }
    }
    let _deleting = Deleting::start(app);
    let result = delete_account(&host, &HttpTransport::new(&config), host.now);
    match result {
        Ok(_) | Err(CycleError::AccountDeleted) => {}
        Err(CycleError::Offline(_)) => {
            return Err(CommandError::NotAllowed(format!(
                "Couldn't reach the sync service. {NOTHING_DELETED} Try again when you're online."
            )))
        }
        Err(CycleError::Unconfirmed(m)) => {
            return Err(CommandError::NotAllowed(format!(
                "Couldn't confirm the deletion with the sync service ({m}). This computer's copy is unchanged. Try again; repeating is safe."
            )))
        }
        Err(CycleError::NeedsSignIn) => {
            if session.end_session(gen, &account.id) {
                crate::session::publish(app);
            }
            return Err(CommandError::NotAllowed(format!(
                "Your sign-in ended. {NOTHING_DELETED} Sign in again, then delete your account."
            )));
        }
        Err(CycleError::Stale) => {
            return Err(CommandError::NotAllowed(format!(
                "The account changed while deleting. {NOTHING_DELETED}"
            )))
        }
        Err(CycleError::Rejected(m)) => {
            return Err(CommandError::NotAllowed(format!(
                "The sync service refused ({m}). {NOTHING_DELETED}"
            )))
        }
        Err(CycleError::Store(e)) => {
            return Err(CommandError::Storage(format!("{e}. {NOTHING_DELETED}")))
        }
    }
    if let Ok(mut i) = state(app).inner.lock() {
        if i.generation == Some(gen) {
            i.view.state = "deleted";
            i.view.merge_offer = None;
        }
    }
    // The service deleted the account. If this computer gained work, or the session moved on,
    // while that was in flight, the copy here is no longer the one the person confirmed:
    // keep it and say so instead of removing work they never saw counted.
    let changed = match host.with_db(|c| store::pending(c)) {
        Some(Ok(p)) => p > confirmed_pending,
        // The session moved on, or this computer's copy can't be read: either way it is no
        // longer the copy the person confirmed.
        _ => true,
    };
    if changed {
        crate::session::note_after_account_delete(app, gen, &account.id, KEPT_COPY);
        crate::session::publish(app);
        publish(app);
        return Ok(session.view());
    }
    crate::session::sign_out_after_account_delete(app, &account.id, gen)
}
