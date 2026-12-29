//! The accounts service: every account, sync and data-control flow, run off the window's
//! thread. It owns the [`Session`] and the sync state, reaches the timer engine only through
//! [`EngineGate`] (the desktop shell's timer service), and tells the window what changed
//! through the `publish` callback.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::Connection;
use work_time_core::export::{self, Export, ExportFormat, SavedExport};
use work_time_core::model::{CmdResult, CommandError};

use super::auth::{self, AuthError, AuthMode, AuthStatus, AuthView, Tokens};
use super::session::{Session, account_profile, local_profile};
use super::sync::store::{self, StoreResult};
use super::sync::{
    CycleError, Host, HttpTransport, SyncConfig, SyncState, SyncStatus, SyncView, delete_account,
    due, merge_offer, record, retarget, run_cycle, set_last_synced, set_offer, set_pending,
    set_syncing,
};

/// What the accounts service needs from the timer engine's single owner (the shell's
/// `TimerService`). Every call may block on the owner's thread, never on the window's.
pub trait EngineGate: Send + Sync + 'static {
    /// The engine owner's clock, in ms.
    fn now(&self) -> i64;
    /// Why the account can't change now (`work_time_core::profile::switch_blocker` of the
    /// current phase), if anything.
    fn blocker(&self) -> Option<&'static str>;
    /// Swaps the open profile for `dir` through the owner's apply funnel
    /// (`work_time_core::profile::switch_profile`) and delivers the alerts it claims.
    fn switch_profile(&self, dir: &Path) -> Result<(), CommandError>;
    /// Republishes a snapshot after sync or a merge changed the open profile's data.
    fn refresh(&self);
    /// Reads the open profile's export under the owner, so a profile switch can't mix data.
    fn export(&self, format: ExportFormat) -> CmdResult<Export>;
}

/// Opens Clerk's hosted page in the system browser.
pub trait Browser: Send + Sync + 'static {
    /// `flow` is the sign-in this page belongs to; an opener that fails later reports it
    /// through [`Accounts::browser_failed`] with the same `flow`.
    fn open(&self, url: &str, flow: u64) -> Result<(), AuthError>;
}

/// What sign-out needs from Calendar (NAU-426), so a grant never outlives its account here.
pub trait Calendar: Send + Sync + 'static {
    /// Forgets the profile's Calendar grant before sign-out; returns the best-effort revoke to
    /// run once the sign-out is done.
    fn forget_for_sign_out(&self, profile: &Path) -> Result<Option<Revoke>, String>;
    /// The account changed: Calendar republishes its view for the new profile.
    fn account_changed(&self);
}

pub type Revoke = Box<dyn FnOnce() + Send>;

/// The account chip and panel's state: the session and sync, never a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountView {
    pub auth: AuthView,
    pub sync: SyncView,
}

/// Every change the Account panel asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    SignIn(AuthMode),
    Cancel,
    /// Sign out keeping this computer's copy. While unsynced work would wait, the first ask
    /// (`confirmed_pending: None`) answers [`Outcome::Confirm`] with the count to show; the
    /// confirmation sends that count back and goes ahead only if it still holds.
    SignOut {
        confirmed_pending: Option<i64>,
    },
    /// Delete this computer's copy and sign out. Always confirmed against a fresh count.
    DeleteCopy {
        confirmed_pending: Option<i64>,
    },
    /// US-131: delete the account's data on the sync service and here.
    DeleteAccount {
        confirmed_pending: Option<i64>,
    },
    SyncNow,
    /// P13: move this computer's signed-out work into the account, or keep it apart.
    Merge {
        accept: bool,
    },
    Export(ExportFormat),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Show this unsynced count and ask the person to confirm.
    Confirm {
        pending: i64,
    },
    Exported(SavedExport),
    Failed(String),
}

/// What the service tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountUpdate {
    View(AccountView),
    Reply { request: Request, outcome: Outcome },
}

pub type Publish = dyn Fn(AccountUpdate) + Send + Sync;

/// Where an export is saved.
pub type Downloads = dyn Fn() -> Option<PathBuf> + Send + Sync;

pub struct Parts {
    pub session: Session,
    pub sync: Result<Option<SyncConfig>, String>,
    pub engine: Arc<dyn EngineGate>,
    pub browser: Arc<dyn Browser>,
    pub calendar: Arc<dyn Calendar>,
    pub downloads: Box<Downloads>,
    pub publish: Box<Publish>,
}

struct Inner {
    session: Session,
    sync: SyncState,
    engine: Arc<dyn EngineGate>,
    browser: Arc<dyn Browser>,
    calendar: Arc<dyn Calendar>,
    downloads: Box<Downloads>,
    publish: Box<Publish>,
    stopping: AtomicBool,
}

/// The accounts service. Cheap to clone; every clone is the same service.
#[derive(Clone)]
pub struct Accounts(Arc<Inner>);

const NOT_SET_UP: &str = "Sync isn't set up in this build yet. Your work stays on this computer.";
const NOTHING_DELETED: &str = "Nothing was deleted.";
const KEPT_COPY: &str = "Your account's data was deleted from the sync service. New work was added here meanwhile, so this computer's copy was kept: export it (JSON), then delete this computer's copy.";
const CHANGED: &str = "Something changed on this computer since you confirmed. Review and confirm again. Nothing was deleted.";

impl Accounts {
    pub fn new(parts: Parts) -> Self {
        Accounts(Arc::new(Inner {
            session: parts.session,
            sync: SyncState::new(parts.sync),
            engine: parts.engine,
            browser: parts.browser,
            calendar: parts.calendar,
            downloads: parts.downloads,
            publish: parts.publish,
            stopping: AtomicBool::new(false),
        }))
    }

    pub fn session(&self) -> &Session {
        &self.0.session
    }

    /// The panel's state now, with the held account's unsynced count read afresh.
    pub fn view(&self) -> AccountView {
        AccountView {
            auth: self.0.session.view(),
            sync: self.sync_view(),
        }
    }

    fn publish(&self) {
        (self.0.publish)(AccountUpdate::View(self.view()));
    }

    fn reply(&self, request: Request, outcome: Outcome) {
        (self.0.publish)(AccountUpdate::Reply { request, outcome });
    }

    /// Runs a request on its own thread and answers through `publish`: the new view first,
    /// then the reply.
    pub fn run(&self, request: Request) {
        let me = self.clone();
        std::thread::spawn(move || {
            let outcome = me.handle(&request);
            me.publish();
            me.reply(request, outcome);
        });
    }

    /// Runs a request on the calling thread. The window uses [`Accounts::run`].
    pub fn handle(&self, request: &Request) -> Outcome {
        let done = |r: CmdResult<()>| match r {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(e.to_string()),
        };
        match request {
            Request::SignIn(mode) => done(self.start(*mode)),
            Request::Cancel => {
                self.0.session.cancel_pending();
                Outcome::Done
            }
            Request::SignOut { confirmed_pending } => self.sign_out_keep(*confirmed_pending),
            Request::DeleteCopy { confirmed_pending } => self.delete_copy(*confirmed_pending),
            Request::DeleteAccount { confirmed_pending } => match confirmed_pending {
                None => self.ask_delete_account(),
                Some(p) => done(self.delete_account_everywhere(*p)),
            },
            Request::SyncNow => {
                self.0.sync.kick(true);
                Outcome::Done
            }
            Request::Merge { accept } => done(self.merge_local(*accept)),
            Request::Export(format) => match self.export(*format) {
                Ok(saved) => Outcome::Exported(saved),
                Err(e) => Outcome::Failed(e.to_string()),
            },
        }
    }

    // ------------------------------------------------------------------ sign-in

    fn start(&self, mode: AuthMode) -> CmdResult<()> {
        let s = &self.0.session;
        let config = match s.auth_config() {
            Ok(c) => c,
            Err(e) => {
                s.note(e.to_string());
                return Ok(());
            }
        };
        if let Some(msg) = self.0.engine.blocker() {
            return Err(CommandError::NotAllowed(msg.into()));
        }
        let generation = match s.begin_pending(mode) {
            Ok(g) => g,
            Err(None) => return Ok(()),
            Err(Some(e)) => return Err(e),
        };
        self.publish();
        let me = self.clone();
        std::thread::spawn(move || {
            let result = me.run_flow(&config, mode, generation);
            match result {
                Ok(()) => {
                    me.0.engine.refresh();
                    me.0.calendar.account_changed();
                    me.0.sync.kick(true);
                }
                Err(e) => me.0.session.fail_flow(generation, &e),
            }
            me.publish();
        });
        Ok(())
    }

    fn run_flow(
        &self,
        config: &auth::AuthConfig,
        mode: AuthMode,
        generation: u64,
    ) -> Result<(), AuthError> {
        let s = &self.0.session;
        let stale = || !s.is_current(generation) || self.0.stopping.load(Ordering::SeqCst);
        let disc = auth::discover(config)?;
        let pending = auth::begin(config, &disc, mode)?;
        if stale() {
            return Err(AuthError::Cancelled);
        }
        self.0
            .browser
            .open(pending.browser_url.as_str(), generation)?;
        let code = pending.wait(&stale, auth::LOGIN_TIMEOUT)?;
        if stale() {
            return Err(AuthError::Cancelled);
        }
        let now = self.0.engine.now();
        let (tokens, account) = auth::exchange(config, &disc, &pending, &code, now)?;
        if stale() {
            return Err(AuthError::Cancelled);
        }
        if let Some(msg) = self.0.engine.blocker() {
            return Err(AuthError::Busy(format!(
                "Signed in, but not switched: {msg} Then sign in again."
            )));
        }
        s.commit_sign_in(generation, account, &tokens, &|dir| {
            self.0.engine.switch_profile(dir).map_err(|e| e.to_string())
        })
    }

    /// The browser couldn't be opened for sign-in `flow`: it ends with that reason, unless a
    /// newer sign-in, cancel or sign-out moved on meanwhile.
    pub fn browser_failed(&self, flow: u64, reason: &str) {
        self.0.session.abandon_flow(
            flow,
            AuthError::Network(format!("couldn't open the browser ({reason})")).to_string(),
        );
        self.publish();
    }

    // ------------------------------------------------------------------ sign-out

    fn sign_out_keep(&self, confirmed: Option<i64>) -> Outcome {
        let auth = self.0.session.view();
        let sync = self.sync_view();
        let configured = !matches!(sync.state, SyncStatus::Off | SyncStatus::Unconfigured);
        if configured
            && sync.pending > 0
            && auth.status == AuthStatus::SignedIn
            && confirmed != Some(sync.pending)
        {
            return Outcome::Confirm {
                pending: sync.pending,
            };
        }
        match self.sign_out(false) {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(e.to_string()),
        }
    }

    fn delete_copy(&self, confirmed: Option<i64>) -> Outcome {
        let Some(pending) = self.held_pending() else {
            return Outcome::Failed(CHECK_FAILED.into());
        };
        if confirmed != Some(pending) {
            return Outcome::Confirm { pending };
        }
        match self.sign_out_as(true, None, Some(pending)) {
            Ok(()) => Outcome::Done,
            Err(e) => Outcome::Failed(e.to_string()),
        }
    }

    /// US-130: the account's tokens, session and local data leave this computer at once; the
    /// server-side revoke is best effort afterwards.
    pub fn sign_out(&self, delete_data: bool) -> CmdResult<()> {
        self.sign_out_as(delete_data, None, None)
    }

    /// With `confirmed` set, the held profile's unsynced count is read again under the
    /// transition lock and must still be the one the person confirmed.
    fn sign_out_as(
        &self,
        delete_data: bool,
        only: Option<(&str, u64)>,
        confirmed: Option<i64>,
    ) -> CmdResult<()> {
        if let Some(msg) = self.0.engine.blocker() {
            return Err(CommandError::NotAllowed(msg.into()));
        }
        let s = &self.0.session;
        let calendar = self.0.calendar.clone();
        let engine = self.0.engine.clone();
        let done = s.sign_out(
            delete_data,
            only,
            |profile| {
                let Some(confirmed) = confirmed else {
                    return Ok(());
                };
                match profile_pending(profile) {
                    Some(p) if p == confirmed => Ok(()),
                    Some(_) => Err(CommandError::NotAllowed(CHANGED.into())),
                    None => Err(CommandError::NotAllowed(CHECK_FAILED.into())),
                }
            },
            |profile| calendar.forget_for_sign_out(profile),
            &|dir| engine.switch_profile(dir),
        )?;
        let Some((signed_out, calendar_revoke)) = done else {
            return Ok(());
        };
        if let (Some(tokens), Ok(config)) = (signed_out.revoke, s.auth_config()) {
            let me = self.clone();
            let done = signed_out.done;
            let generation = signed_out.generation;
            std::thread::spawn(move || {
                let revoked =
                    auth::discover(&config).and_then(|d| auth::revoke(&config, &d, &tokens));
                let s = &me.0.session;
                if !s.is_current(generation) || revoked.is_ok() {
                    return;
                }
                s.note(format!(
                    "{done} Couldn't reach Clerk, so your sign-in may stay active on the server."
                ));
                me.publish();
            });
        }
        self.0.engine.refresh();
        self.0.calendar.account_changed();
        if let Some(revoke) = calendar_revoke {
            std::thread::spawn(revoke);
        }
        self.0.sync.kick(true);
        Ok(())
    }

    // ------------------------------------------------------------------ sync

    fn host(&self, generation: u64, account_id: String) -> AppHost<'_> {
        let db =
            work_time_core::profile::database(&account_profile(self.0.session.base(), &account_id));
        AppHost {
            session: &self.0.session,
            generation,
            account_id,
            db,
            now: self.0.engine.now(),
        }
    }

    /// Unsynced changes in the profile this computer holds, counted now rather than at the last
    /// worker tick, so a destructive confirmation never relies on a stale count.
    fn held_pending(&self) -> Option<i64> {
        let session = &self.0.session;
        session
            .with_held_account(|a| profile_pending(&account_profile(session.base(), &a.id)))
            .flatten()
    }

    fn sync_view(&self) -> SyncView {
        let target = self
            .0
            .session
            .sync_target()
            .map(|(generation, _)| generation);
        let mut v = self.0.sync.view_for(target);
        if let Some(p) = self.held_pending() {
            v.pending = p;
        }
        v
    }

    /// One worker step: follow the session, keep the view current, and sync when due.
    pub fn step(&self) {
        let session = &self.0.session;
        let sync = &self.0.sync;
        if sync.deleting() {
            // An account deletion is in flight: nothing may change this profile until the
            // service answers.
            return;
        }
        let before = sync.view();
        let changed = |me: &Self| {
            if me.0.sync.view() != before {
                me.publish();
            }
        };
        let Some((generation, account)) = session.sync_target() else {
            let idle = match session.view().status {
                AuthStatus::NeedsSignIn => SyncStatus::NeedsSignIn,
                _ => SyncStatus::Off,
            };
            retarget(sync, None, idle, None);
            if let Some(p) = self.held_pending() {
                sync.set_held_pending(p);
            }
            changed(self);
            return;
        };
        let host = self.host(generation, account.id.clone());
        if retarget(sync, Some(generation), SyncStatus::Syncing, None) {
            if let Some(Ok(at)) = host.with_db(|c| store::last_synced(c, &account.id)) {
                set_last_synced(sync, generation, at);
            }
            let local = work_time_core::profile::database(&local_profile(session.base()));
            if let Some(Ok(offer)) = host.with_db(|c| merge_offer(&local, c)) {
                set_offer(sync, generation, offer);
            }
        }
        let config = match sync.config() {
            Ok(Some(c)) => c.clone(),
            other => {
                let msg = match other {
                    Err(e) => e.clone(),
                    _ => NOT_SET_UP.to_string(),
                };
                let pending = host.with_db(|c| store::pending(c)).and_then(Result::ok);
                sync.set_unconfigured(msg, pending);
                changed(self);
                return;
            }
        };
        let pending = match host.with_db(|c| store::pending(c)) {
            Some(Ok(p)) => p,
            _ => return,
        };
        set_pending(sync, generation, pending);
        let now = host.now;
        let Some(pull) = due(sync, now, pending > 0) else {
            changed(self);
            return;
        };
        set_syncing(sync, generation);
        self.publish();
        let result = run_cycle(&host, &HttpTransport::new(&config), pull, now);
        if matches!(result, Err(CycleError::NeedsSignIn)) {
            session.end_session(generation, &account.id);
        }
        record(sync, generation, now, pull, &result);
        self.publish();
        if matches!(&result, Ok(r) if r.applied > 0) {
            self.0.engine.refresh();
        }
    }

    /// Starts the background sync worker: it wakes on [`Request::SyncNow`], sign-in and
    /// sign-out, and every few seconds otherwise, until [`Accounts::stop`].
    pub fn start_worker(&self) -> std::thread::JoinHandle<()> {
        let me = self.clone();
        std::thread::spawn(move || {
            loop {
                super::sync::wait(&me.0.sync);
                if me.0.stopping.load(Ordering::SeqCst) {
                    break;
                }
                me.step();
            }
        })
    }

    /// Stops the worker and any pending browser sign-in, for quit.
    pub fn stop(&self) {
        self.0.stopping.store(true, Ordering::SeqCst);
        self.0.sync.kick(false);
    }

    fn merge_local(&self, accept: bool) -> CmdResult<()> {
        let session = &self.0.session;
        let Some((generation, account)) = session.sync_target() else {
            return Err(CommandError::NotAllowed("Sign in first.".into()));
        };
        if self.0.sync.deleting() {
            return Err(CommandError::NotAllowed(
                "Wait for the account deletion to finish.".into(),
            ));
        }
        if self.0.sync.view().state == SyncStatus::Deleted {
            return Err(CommandError::NotAllowed(
                "This account was deleted, so nothing can move into it.".into(),
            ));
        }
        let local = work_time_core::profile::database(&local_profile(session.base()));
        let host = self.host(generation, account.id);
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
                ));
            }
            Some(Err(e)) => return Err(CommandError::Storage(e.to_string())),
            Some(Ok(())) => {}
        }
        set_offer(&self.0.sync, generation, None);
        self.0.engine.refresh();
        self.0.sync.kick(true);
        Ok(())
    }

    // ------------------------------------------------------------------ account deletion

    fn ask_delete_account(&self) -> Outcome {
        match self.held_pending() {
            Some(pending) => Outcome::Confirm { pending },
            None => Outcome::Failed(CHECK_FAILED.into()),
        }
    }

    /// US-131: deletes the signed-in account's data on the sync service, then removes this
    /// computer's copy and signs out. If the service can't confirm the deletion, nothing
    /// changes here. `confirmed_pending` is the unsynced count the person was shown; if this
    /// computer no longer holds exactly that, nothing is sent.
    pub fn delete_account_everywhere(&self, confirmed_pending: i64) -> CmdResult<()> {
        let session = &self.0.session;
        let Some((generation, account)) = session.sync_target() else {
            return Err(CommandError::NotAllowed(
                "Sign in to delete your account. Nothing was deleted.".into(),
            ));
        };
        let config = match self.0.sync.config() {
            Ok(Some(c)) => c.clone(),
            _ => {
                return Err(CommandError::NotAllowed(
                    "Sync isn't set up, so there's no account data on a server. To remove what's on this computer, use Delete this computer's copy.".into(),
                ));
            }
        };
        if let Some(msg) = self.0.engine.blocker() {
            return Err(CommandError::NotAllowed(format!("{msg} {NOTHING_DELETED}")));
        }
        let host = self.host(generation, account.id.clone());
        // Fail closed: the count the person confirmed must still be the count on this computer,
        // and the session must still be the one they confirmed in.
        match host.with_db(|c| store::pending(c)) {
            Some(Ok(p)) if p == confirmed_pending => {}
            _ => return Err(CommandError::NotAllowed(CHANGED.into())),
        }
        let _deleting = Deleting::start(&self.0.sync);
        let result = delete_account(&host, &HttpTransport::new(&config), host.now);
        match result {
            Ok(_) | Err(CycleError::AccountDeleted) => {}
            Err(CycleError::Offline(_)) => {
                return Err(CommandError::NotAllowed(format!(
                    "Couldn't reach the sync service. {NOTHING_DELETED} Try again when you're online."
                )));
            }
            Err(CycleError::Unconfirmed(m)) => {
                return Err(CommandError::NotAllowed(format!(
                    "Couldn't confirm the deletion with the sync service ({m}). This computer's copy is unchanged. Try again; repeating is safe."
                )));
            }
            Err(CycleError::NeedsSignIn) => {
                session.end_session(generation, &account.id);
                return Err(CommandError::NotAllowed(format!(
                    "Your sign-in ended. {NOTHING_DELETED} Sign in again, then delete your account."
                )));
            }
            Err(CycleError::Stale) => {
                return Err(CommandError::NotAllowed(format!(
                    "The account changed while deleting. {NOTHING_DELETED}"
                )));
            }
            Err(CycleError::Rejected(m)) => {
                return Err(CommandError::NotAllowed(format!(
                    "The sync service refused ({m}). {NOTHING_DELETED}"
                )));
            }
            Err(CycleError::Store(e)) => {
                return Err(CommandError::Storage(format!("{e}. {NOTHING_DELETED}")));
            }
        }
        self.0.sync.mark_deleted(generation);
        // The service deleted the account. If this computer gained work, or the session moved
        // on, while that was in flight, the copy here is no longer the one the person
        // confirmed: keep it and say so instead of removing work they never saw counted.
        let changed = match host.with_db(|c| store::pending(c)) {
            Some(Ok(p)) => p > confirmed_pending,
            _ => true,
        };
        if changed {
            session.note_while_current(generation, &account.id, KEPT_COPY);
            return Ok(());
        }
        if let Some(msg) = self.0.engine.blocker() {
            return Err(CommandError::NotAllowed(format!(
                "Your account's data was deleted from the sync service. {msg} Then use Delete this computer's copy."
            )));
        }
        self.sign_out_as(true, Some((&account.id, generation)), None)
    }

    // ------------------------------------------------------------------ export

    /// US-121: saves the open profile's work to the Downloads folder, signed in or out.
    pub fn export(&self, format: ExportFormat) -> CmdResult<SavedExport> {
        let export = self.0.engine.export(format)?;
        let dir = (self.0.downloads)().ok_or_else(|| {
            CommandError::NotFound(
                "Couldn't find your Downloads folder, so nothing was saved.".into(),
            )
        })?;
        let path = export::save(&dir, &export).map_err(|e| {
            CommandError::Storage(format!("Couldn't save the export in Downloads ({e})."))
        })?;
        Ok(SavedExport {
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(export.file_name),
            folder: dir.display().to_string(),
        })
    }
}

/// Nothing is deleted when the unsynced count can't be read: there would be nothing to confirm.
/// Unsynced changes in `profile`'s database, counted now; `None` when it can't be read.
fn profile_pending(profile: &Path) -> Option<i64> {
    let db = work_time_core::profile::database(profile);
    if !db.exists() {
        return Some(0);
    }
    store::open(&db).and_then(|c| store::pending(&c)).ok()
}

pub const CHECK_FAILED: &str = "Couldn't check for unsynced changes. Nothing was deleted.";

/// Marks the account deletion as in flight for as long as it runs, so the worker and a merge
/// can't change this profile while the service decides.
struct Deleting<'a>(&'a SyncState);

impl<'a> Deleting<'a> {
    fn start(sync: &'a SyncState) -> Self {
        sync.set_deleting(true);
        Deleting(sync)
    }
}

impl Drop for Deleting<'_> {
    fn drop(&mut self) {
        self.0.set_deleting(false);
    }
}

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

    fn is_current(&self) -> bool {
        self.session
            .while_current(self.generation, &self.account_id, || ())
            .is_some()
    }

    fn tokens(&self) -> Option<Tokens> {
        self.session.load_tokens(&self.account_id)
    }

    fn refresh(&self, tokens: &Tokens) -> Option<Result<Tokens, AuthError>> {
        if !self.is_current() {
            return None;
        }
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
