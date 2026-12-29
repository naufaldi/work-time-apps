//! Sync between a person's computers (TRD §6.3). The local database stays the source of truth;
//! a background worker uploads the outbox and pulls other devices' changes from the sync
//! service. A running timer never syncs (P14), and every result is dropped if the account or
//! profile changed while it was in flight (TRD §6.4).
//!
//! The wire protocol with `sync-service/` stays compatible with existing computers and records.

pub mod store;

use std::path::PathBuf;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use url::Url;

use super::auth::{AuthError, Tokens};
use store::{LocalData, Op, Record, StoreError, StoreResult};

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const PUSH_BATCH: usize = 100;
const PULL_LIMIT: i64 = 200;
/// How often a signed-in computer asks for other devices' changes (US-126: within 1 min).
pub const PULL_EVERY_MS: i64 = 30_000;
const TICK: Duration = Duration::from_secs(5);
const BACKOFF_MIN_MS: i64 = 5_000;
const BACKOFF_MAX_MS: i64 = 5 * 60_000;

/// The sync service's public URL. Unset means sync is off; release builds require https.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncConfig {
    pub base: Url,
}

impl SyncConfig {
    pub fn from_env() -> Result<Option<Self>, String> {
        let v = super::runtime_setting("WORK_TIME_SYNC_URL")
            .or_else(|| option_env!("WORK_TIME_SYNC_URL").map(str::to_string));
        Self::parse(v)
    }

    pub fn parse(v: Option<String>) -> Result<Option<Self>, String> {
        let Some(v) = v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) else {
            return Ok(None);
        };
        let mut base =
            Url::parse(&v).map_err(|_| "The sync service URL isn't a valid URL.".to_string())?;
        if !super::auth::secure_url(&base) {
            return Err("The sync service URL must use https.".into());
        }
        if !base.path().ends_with('/') {
            let p = format!("{}/", base.path());
            base.set_path(&p);
        }
        Ok(Some(Self { base }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// The service didn't accept the access token.
    Unauthorized,
    /// No answer, a timeout or a server error: try again later, never treated as revoked.
    Offline(String),
    /// The request reached the service but its answer never arrived or can't be read, so what
    /// the service did is unknown. Only the deletion path tells this apart.
    Unconfirmed(String),
    /// The service refused the request itself.
    Rejected(String),
    /// The service's own answer that the account's data was deleted, naming its epoch.
    Gone { epoch: i64 },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub records: Vec<Record>,
    pub cursor: i64,
    pub more: bool,
    #[serde(default)]
    pub epoch: Option<i64>,
}

/// What the service says about the account before this computer uploads or deletes anything.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub epoch: i64,
    /// When the account's data was last deleted, if it ever was.
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PushBody<'a> {
    device_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    epoch: Option<i64>,
    ops: &'a [Op],
}

#[derive(Deserialize)]
struct PushReply {
    acked: Vec<String>,
    #[serde(default)]
    epoch: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeleteBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    epoch: Option<i64>,
    request_id: &'a str,
}

#[derive(Deserialize)]
struct DeleteReply {
    deleted: bool,
    epoch: i64,
}

/// HTTP to the sync service, with the Clerk access token on every request.
pub struct HttpTransport {
    base: Url,
    agent: ureq::Agent,
}

/// The service's own answer that an account's data was deleted: exactly this body, naming the
/// generation that followed the deletion. Any other 410 (a retired route, an intermediary) is
/// not a deletion.
fn deletion_answer(r: ureq::Response) -> Option<i64> {
    let text = r.into_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let obj = v.as_object()?;
    if obj.len() != 2 || obj.get("error")?.as_str()? != "account deleted" {
        return None;
    }
    obj.get("epoch")?.as_i64()
}

fn error_text(r: ureq::Response) -> Option<String> {
    let text = r.into_string().ok()?;
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()?
        .get("error")?
        .as_str()
        .map(str::to_string)
}

fn transport_err(e: ureq::Error) -> TransportError {
    match e {
        ureq::Error::Status(401, _) => TransportError::Unauthorized,
        ureq::Error::Status(410, r) => match deletion_answer(r) {
            Some(epoch) => TransportError::Gone { epoch },
            None => TransportError::Rejected("HTTP 410".into()),
        },
        ureq::Error::Status(code, _) if code >= 500 || code == 429 => {
            TransportError::Offline(format!("HTTP {code}"))
        }
        ureq::Error::Status(code, r) => {
            TransportError::Rejected(error_text(r).unwrap_or_else(|| format!("HTTP {code}")))
        }
        ureq::Error::Transport(t) => TransportError::Offline(t.kind().to_string()),
    }
}

/// The deletion's own reading of a failed request. A request that never left this computer
/// (no connection, no name resolution) means nothing was deleted; anything that may have
/// reached the service leaves the outcome unconfirmed.
fn delete_transport_err(e: ureq::Error) -> TransportError {
    match e {
        ureq::Error::Status(401, _) => TransportError::Unauthorized,
        ureq::Error::Status(410, r) => match deletion_answer(r) {
            Some(epoch) => TransportError::Gone { epoch },
            None => TransportError::Rejected("HTTP 410".into()),
        },
        ureq::Error::Status(code, r) => {
            let text = error_text(r);
            // The service answers 503 when it can't check the token: it refused before it
            // touched the account, so nothing was deleted.
            if code == 503 && text.as_deref() == Some("unavailable") {
                return TransportError::Offline(format!("HTTP {code}"));
            }
            if code >= 500 || code == 429 {
                return TransportError::Unconfirmed(format!("HTTP {code}"));
            }
            TransportError::Rejected(text.unwrap_or_else(|| format!("HTTP {code}")))
        }
        ureq::Error::Transport(t) => match t.kind() {
            ureq::ErrorKind::ConnectionFailed | ureq::ErrorKind::Dns => {
                TransportError::Offline(t.kind().to_string())
            }
            other => TransportError::Unconfirmed(other.to_string()),
        },
    }
}

impl HttpTransport {
    pub fn new(config: &SyncConfig) -> Self {
        Self {
            base: config.base.clone(),
            agent: ureq::AgentBuilder::new()
                .timeout(HTTP_TIMEOUT)
                .redirects(0)
                .build(),
        }
    }

    fn url(&self, path: &str) -> String {
        self.base
            .join(path)
            .map(|u| u.to_string())
            .unwrap_or_default()
    }

    pub fn push(
        &self,
        token: &str,
        device_id: &str,
        ops: &[Op],
    ) -> Result<Vec<String>, TransportError> {
        self.push_at(token, device_id, None, ops)
            .map(|(acked, _)| acked)
    }

    pub fn pull(&self, token: &str, after: i64) -> Result<Page, TransportError> {
        self.pull_at(token, None, after)
    }

    /// Uploads operations under the account epoch this profile knows (none before its first
    /// sync); returns the acknowledged ids and the service's epoch.
    pub fn push_at(
        &self,
        token: &str,
        device_id: &str,
        epoch: Option<i64>,
        ops: &[Op],
    ) -> Result<(Vec<String>, Option<i64>), TransportError> {
        let reply: PushReply = self
            .agent
            .post(&self.url("v1/push"))
            .set("Authorization", &format!("Bearer {token}"))
            .send_json(PushBody {
                device_id,
                epoch,
                ops,
            })
            .map_err(transport_err)?
            .into_json()
            .map_err(|e| TransportError::Offline(e.to_string()))?;
        Ok((reply.acked, reply.epoch))
    }

    pub fn pull_at(
        &self,
        token: &str,
        epoch: Option<i64>,
        after: i64,
    ) -> Result<Page, TransportError> {
        let mut req = self
            .agent
            .get(&self.url("v1/changes"))
            .query("after", &after.to_string())
            .query("limit", &PULL_LIMIT.to_string());
        if let Some(e) = epoch {
            req = req.query("epoch", &e.to_string());
        }
        req.set("Authorization", &format!("Bearer {token}"))
            .call()
            .map_err(transport_err)?
            .into_json()
            .map_err(|e| TransportError::Offline(e.to_string()))
    }

    /// Asks the service what generation this account is on and when it was last deleted.
    pub fn account(&self, token: &str) -> Result<AccountInfo, TransportError> {
        self.agent
            .get(&self.url("v1/account"))
            .set("Authorization", &format!("Bearer {token}"))
            .call()
            .map_err(transport_err)?
            .into_json()
            .map_err(|e| TransportError::Offline(e.to_string()))
    }

    /// Asks the service to delete every record of the token's account. Returns the new epoch.
    pub fn delete_account(
        &self,
        token: &str,
        epoch: Option<i64>,
        request_id: &str,
    ) -> Result<i64, TransportError> {
        let reply: DeleteReply = self
            .agent
            .post(&self.url("v1/account/delete"))
            .set("Authorization", &format!("Bearer {token}"))
            .send_json(DeleteBody { epoch, request_id })
            .map_err(delete_transport_err)?
            .into_json()
            .map_err(|e| TransportError::Unconfirmed(e.to_string()))?;
        if !reply.deleted {
            return Err(TransportError::Rejected(
                "the account wasn't deleted".into(),
            ));
        }
        Ok(reply.epoch)
    }
}

/// What one sync cycle needs from its surroundings. The app binds it to the signed-in
/// session; tests bind it to a plain profile folder.
pub trait Host {
    fn account_id(&self) -> &str;
    fn is_current(&self) -> bool;
    fn tokens(&self) -> Option<Tokens>;
    /// Renews the access token and stores the rotated pair. `None` if the session moved on.
    fn refresh(&self, tokens: &Tokens) -> Option<Result<Tokens, AuthError>>;
    /// Runs one short database step while the profile is still current; `None` if it isn't.
    fn with_db<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> StoreResult<T>,
    ) -> Option<StoreResult<T>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CycleError {
    /// The account or profile changed mid-cycle; the result was dropped.
    Stale,
    Offline(String),
    NeedsSignIn,
    Rejected(String),
    /// The request reached the service but its answer never arrived or can't be read, so
    /// whether it acted is unknown.
    Unconfirmed(String),
    Store(StoreError),
    /// The account's synced data was deleted (from this or another computer). Nothing from
    /// this profile is uploaded again.
    AccountDeleted,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CycleReport {
    pub pushed: usize,
    pub applied: usize,
    pub pending: i64,
    /// The service answered an upload or a check. False when a pass found nothing to send and
    /// no check was due, so nothing was confirmed.
    pub contacted: bool,
}

fn db<H: Host, T>(
    host: &H,
    f: impl FnOnce(&mut Connection) -> StoreResult<T>,
) -> Result<T, CycleError> {
    match host.with_db(f) {
        None => Err(CycleError::Stale),
        Some(Err(e)) => Err(CycleError::Store(e)),
        Some(Ok(v)) => Ok(v),
    }
}

struct Authed<'a, H: Host> {
    host: &'a H,
    tokens: Tokens,
    refreshed: bool,
}

impl<H: Host> Authed<'_, H> {
    fn renew(&mut self) -> Result<(), CycleError> {
        if self.refreshed || self.tokens.refresh_token.is_none() {
            return Err(CycleError::NeedsSignIn);
        }
        self.refreshed = true;
        match self.host.refresh(&self.tokens) {
            None => Err(CycleError::Stale),
            Some(Ok(t)) => {
                self.tokens = t;
                Ok(())
            }
            Some(Err(AuthError::SessionEnded)) => Err(CycleError::NeedsSignIn),
            Some(Err(e)) => Err(CycleError::Offline(e.to_string())),
        }
    }

    /// Sends a request; a rejected token is renewed once and the request retried. `bound` is
    /// the generation this profile syncs against, used to tell a real deletion answer from an
    /// ambiguous one.
    fn call<T>(
        &mut self,
        bound: Option<i64>,
        f: impl Fn(&str) -> Result<T, TransportError>,
    ) -> Result<T, CycleError> {
        loop {
            match f(&self.tokens.access_token) {
                Ok(v) => return Ok(v),
                Err(TransportError::Unauthorized) => self.renew()?,
                Err(TransportError::Offline(m)) => return Err(CycleError::Offline(m)),
                Err(TransportError::Unconfirmed(m)) => return Err(CycleError::Unconfirmed(m)),
                Err(TransportError::Rejected(m)) => return Err(CycleError::Rejected(m)),
                Err(TransportError::Gone { epoch }) => return Err(self.gone(bound, epoch)),
            }
        }
    }

    /// Only the service's own deletion answer, naming a generation newer than this profile's,
    /// means the account's data was deleted. Anything else leaves the local copy alone.
    fn gone(&self, bound: Option<i64>, epoch: i64) -> CycleError {
        if bound.is_some_and(|b| epoch <= b) {
            return CycleError::Rejected("unexpected deletion answer".into());
        }
        let _ = self.host.with_db(|c| store::set_account_deleted(c));
        CycleError::AccountDeleted
    }
}

/// Binds this profile to the account's generation before anything is uploaded or deleted. A
/// profile that was created before the account's last deletion is told the account was
/// deleted instead of uploading its old work into the generation that followed it.
fn ensure_epoch<H: Host>(
    bound: Option<i64>,
    authed: &mut Authed<'_, H>,
    transport: &HttpTransport,
) -> Result<i64, CycleError> {
    if let Some(bound) = bound {
        return Ok(bound);
    }
    let host = authed.host;
    let info = authed.call(None, |t| transport.account(t))?;
    if let Some(deleted) = info.deleted_at {
        let created = db(host, |c| store::created_at(c))?.unwrap_or(0);
        if created < deleted {
            db(host, |c| store::set_account_deleted(c))?;
            return Err(CycleError::AccountDeleted);
        }
    }
    db(host, |c| store::set_epoch(c, info.epoch))?;
    Ok(info.epoch)
}

/// A reply that names another generation means the account moved on under this cycle.
fn same_epoch(bound: i64, seen: Option<i64>) -> Result<(), CycleError> {
    match seen {
        Some(e) if e != bound => Err(CycleError::Rejected(
            "the account's generation changed".into(),
        )),
        _ => Ok(()),
    }
}

/// One sync pass: queue local edits, upload them, then (when `pull`) apply other devices'
/// changes page by page. Each page lands in one transaction with its cursor.
pub fn run_cycle<H: Host>(
    host: &H,
    transport: &HttpTransport,
    pull: bool,
    now: i64,
) -> Result<CycleReport, CycleError> {
    let account = host.account_id();
    let deleted = db(host, |c| {
        let deleted = store::account_deleted(c)?;
        if !deleted {
            store::stamp(c, account)?;
        }
        Ok(deleted)
    })?;
    if deleted {
        return Err(CycleError::AccountDeleted);
    }
    let tokens = host.tokens().ok_or(CycleError::NeedsSignIn)?;
    let mut authed = Authed {
        host,
        tokens,
        refreshed: false,
    };
    if authed.tokens.expires_at.is_some_and(|t| t <= now + 60_000) {
        authed.renew()?;
    }
    let (device, bound) = db(host, |c| Ok((store::device_id(c)?, store::epoch(c)?)))?;
    let epoch = ensure_epoch(bound, &mut authed, transport)?;
    let mut report = CycleReport::default();
    let first_cursor = loop {
        let (ops, cursor) = db(host, |c| {
            let ops = store::outbox(c, account, PUSH_BATCH)?;
            let cursor = if ops.is_empty() && (pull || report.pushed > 0) {
                Some(store::cursor(c)?)
            } else {
                None
            };
            Ok((ops, cursor))
        })?;
        if ops.is_empty() {
            break cursor;
        }
        let ids: Vec<String> = ops.iter().map(|o| o.op_id.clone()).collect();
        if !host.is_current() {
            return Err(CycleError::Stale);
        }
        let (acked, seen) = authed.call(Some(epoch), |t| {
            transport.push_at(t, &device, Some(epoch), &ops)
        })?;
        same_epoch(epoch, seen)?;
        let acked: Vec<String> = acked.into_iter().filter(|a| ids.contains(a)).collect();
        if acked.is_empty() {
            return Err(CycleError::Rejected(
                "the service acknowledged nothing".into(),
            ));
        }
        report.pushed += acked.len();
        db(host, |c| store::ack(c, &acked))?;
    };
    if let Some(mut after) = first_cursor {
        if !host.is_current() {
            return Err(CycleError::Stale);
        }
        loop {
            let page = authed.call(Some(epoch), |t| transport.pull_at(t, Some(epoch), after))?;
            same_epoch(epoch, page.epoch)?;
            if page.cursor < after {
                return Err(CycleError::Rejected("the service went back in time".into()));
            }
            report.applied += db(host, |c| {
                if page.records.is_empty() && !page.more && page.cursor == after {
                    store::apply_unchanged_page(c, account, after)
                } else {
                    store::apply_page(c, account, &page.records, page.cursor)
                }
            })?;
            if !page.more || page.cursor == after {
                break;
            }
            after = db(host, |c| store::cursor(c))?;
        }
    }
    report.contacted = first_cursor.is_some();
    if report.contacted {
        // Best effort: the sync already happened, so failing to save its time can't undo it.
        let _ = db(host, |c| store::set_last_synced(c, now));
    }
    report.pending = db(host, |c| store::pending(c))?;
    Ok(report)
}

/// US-131: deletes the account's synced data on the service. The request id is kept in the
/// profile, so a retry after a lost reply repeats the same deletion instead of refusing it.
/// Returns the account's new epoch; `AccountDeleted` means another computer already deleted
/// it. Changes nothing on this computer.
pub fn delete_account<H: Host>(
    host: &H,
    transport: &HttpTransport,
    now: i64,
) -> Result<i64, CycleError> {
    if db(host, |c| store::account_deleted(c))? {
        return Err(CycleError::AccountDeleted);
    }
    let account = host.account_id().to_string();
    db(host, |c| store::stamp(c, &account))?;
    let tokens = host.tokens().ok_or(CycleError::NeedsSignIn)?;
    let mut authed = Authed {
        host,
        tokens,
        refreshed: false,
    };
    if authed.tokens.expires_at.is_some_and(|t| t <= now + 60_000) {
        authed.renew()?;
    }
    let epoch = ensure_epoch(db(host, |c| store::epoch(c))?, &mut authed, transport)?;
    let request = db(host, |c| store::delete_request(c))?;
    authed.call(Some(epoch), |t| {
        transport.delete_account(t, Some(epoch), &request)
    })
}

/// Where sync stands for the account this computer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncStatus {
    /// Signed out: nothing to sync.
    Off,
    /// No sync service in this build.
    Unconfigured,
    Syncing,
    Synced,
    Offline,
    NeedsSignIn,
    Error,
    /// The account's synced data was deleted; terminal for this profile.
    Deleted,
}

/// What the window may know about sync. Never carries a token.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncView {
    pub state: SyncStatus,
    pub pending: i64,
    /// When the service last answered a sync for this account on this computer.
    pub last_synced_at: Option<i64>,
    pub message: Option<String>,
    pub merge_offer: Option<LocalData>,
}

struct Inner {
    view: SyncView,
    /// Session generation the view and offer belong to.
    generation: Option<u64>,
    wake: bool,
    force: bool,
    next_try: i64,
    backoff: i64,
    last_pull: i64,
    /// An account deletion is on its way to the service: nothing may change this profile
    /// until it answers.
    deleting: bool,
}

/// Managed sync state: the view plus the worker's wake-up flags.
pub struct SyncState {
    config: Result<Option<SyncConfig>, String>,
    inner: Mutex<Inner>,
    cv: Condvar,
}

impl SyncState {
    pub fn new(config: Result<Option<SyncConfig>, String>) -> Self {
        Self {
            config,
            inner: Mutex::new(Inner {
                view: SyncView {
                    state: SyncStatus::Off,
                    pending: 0,
                    last_synced_at: None,
                    message: None,
                    merge_offer: None,
                },
                generation: None,
                wake: false,
                force: false,
                next_try: 0,
                backoff: 0,
                last_pull: 0,
                deleting: false,
            }),
            cv: Condvar::new(),
        }
    }

    pub fn view(&self) -> SyncView {
        self.inner
            .lock()
            .map(|i| i.view.clone())
            .unwrap_or_else(|p| p.into_inner().view.clone())
    }

    /// The view for the account signed in as `target`. Until the worker follows a switch, the
    /// last account's state, message, offer and sync time are held back.
    pub fn view_for(&self, target: Option<u64>) -> SyncView {
        let i = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let behind = target.is_some() && i.generation.is_some() && i.generation != target;
        if behind && i.view.state != SyncStatus::Unconfigured {
            return SyncView {
                state: SyncStatus::Syncing,
                pending: 0,
                last_synced_at: None,
                message: None,
                merge_offer: None,
            };
        }
        i.view.clone()
    }

    /// Wakes the worker. `force` also pulls and skips any backoff (Sync now, sign-in).
    pub fn kick(&self, force: bool) {
        if let Ok(mut i) = self.inner.lock() {
            i.wake = true;
            i.force |= force;
        }
        self.cv.notify_all();
    }

    /// Whether an account deletion is in flight.
    pub fn deleting(&self) -> bool {
        self.inner
            .lock()
            .map(|i| i.deleting)
            .unwrap_or_else(|p| p.into_inner().deleting)
    }

    pub fn set_deleting(&self, on: bool) {
        if let Ok(mut i) = self.inner.lock() {
            i.deleting = on;
        }
    }
}

/// Maps a cycle outcome to what the footer and Account panel say.
pub fn describe(result: &Result<CycleReport, CycleError>) -> (SyncStatus, Option<String>) {
    match result {
        Ok(r) if r.pending > 0 => (SyncStatus::Syncing, None),
        Ok(_) => (SyncStatus::Synced, None),
        Err(CycleError::Offline(_)) => (
            SyncStatus::Offline,
            Some("Can't reach the sync service. Your work is saved here and uploads when you're back online.".into()),
        ),
        Err(CycleError::NeedsSignIn) => (
            SyncStatus::NeedsSignIn,
            Some("Your sign-in ended. Sync is paused and your work stays on this computer.".into()),
        ),
        Err(CycleError::Rejected(m)) => (SyncStatus::Error, Some(format!("Sync stopped: {m}. It retries shortly."))),
        Err(CycleError::Unconfirmed(m)) => (
            SyncStatus::Error,
            Some(format!("Sync stopped: {m}. It retries shortly.")),
        ),
        Err(CycleError::Store(StoreError::WrongAccount)) => (
            SyncStatus::Error,
            Some(StoreError::WrongAccount.to_string()),
        ),
        Err(CycleError::Store(e)) => (SyncStatus::Error, Some(format!("Sync stopped: {e}. It retries shortly."))),
        Err(CycleError::Stale) => (SyncStatus::Syncing, None),
        Err(CycleError::AccountDeleted) => (
            SyncStatus::Deleted,
            Some("This account was deleted, so sync is off. Work on this computer stays here: export JSON first if you want to keep it, or delete this computer's copy.".into()),
        ),
    }
}

/// Whether the signed-out profile holds work to offer for moving into this account (P13).
pub fn merge_offer(
    local: &std::path::Path,
    account: &mut Connection,
) -> StoreResult<Option<LocalData>> {
    if store::merge_declined(account)? || !local.exists() {
        return Ok(None);
    }
    let conn = store::open(local)?;
    let data = store::local_data(&conn)?;
    Ok((data.tasks > 0 || data.sessions > 0 || data.drinks > 0).then_some(data))
}

/// The worker's view of where to sync right now.
pub struct Target {
    pub generation: u64,
    pub account_id: String,
    pub profile: PathBuf,
    pub local: PathBuf,
}

/// Decides whether the worker should run a cycle now, and whether it should pull.
pub fn due(state: &SyncState, now: i64, has_pending: bool) -> Option<bool> {
    let mut i = state.inner.lock().ok()?;
    let force = std::mem::take(&mut i.force);
    i.wake = false;
    if !force && now < i.next_try {
        return None;
    }
    let pull = force || now - i.last_pull >= PULL_EVERY_MS;
    (pull || has_pending).then_some(pull)
}

/// Records a cycle's outcome: success clears the backoff, failure doubles it up to 5 min.
pub fn record(
    state: &SyncState,
    generation: u64,
    now: i64,
    pulled: bool,
    result: &Result<CycleReport, CycleError>,
) {
    let Ok(mut i) = state.inner.lock() else {
        return;
    };
    if i.generation != Some(generation) || matches!(result, Err(CycleError::Stale)) {
        return;
    }
    let (s, message) = describe(result);
    match result {
        Ok(r) => {
            i.backoff = 0;
            i.next_try = 0;
            if pulled {
                i.last_pull = now;
            }
            i.view.pending = r.pending;
            if r.contacted {
                i.view.last_synced_at = Some(now);
            }
        }
        Err(CycleError::AccountDeleted) => {
            // Terminal for this profile: no request is made again, and the state never
            // moves back to syncing or offline.
            i.backoff = BACKOFF_MAX_MS;
            i.next_try = now + i.backoff;
            i.view.merge_offer = None;
        }
        Err(_) => {
            i.backoff = (i.backoff * 2).clamp(BACKOFF_MIN_MS, BACKOFF_MAX_MS);
            i.next_try = now + i.backoff;
        }
    }
    i.view.state = s;
    i.view.message = message;
}

/// Points the view at a session generation, resetting everything that belonged to the last one.
pub fn retarget(
    state: &SyncState,
    generation: Option<u64>,
    idle_state: SyncStatus,
    message: Option<String>,
) -> bool {
    let Ok(mut i) = state.inner.lock() else {
        return false;
    };
    let changed = i.generation != generation;
    if changed {
        i.generation = generation;
        i.view = SyncView {
            state: idle_state,
            pending: 0,
            last_synced_at: None,
            message: None,
            merge_offer: None,
        };
        i.backoff = 0;
        i.next_try = 0;
        i.last_pull = 0;
        i.force = generation.is_some();
    }
    if generation.is_none() {
        i.view.state = idle_state;
        i.view.message = message;
    }
    changed
}

pub fn set_pending(state: &SyncState, generation: u64, pending: i64) {
    if let Ok(mut i) = state.inner.lock()
        && i.generation == Some(generation)
    {
        i.view.pending = pending;
        if i.view.state == SyncStatus::Synced && pending > 0 {
            i.view.state = SyncStatus::Syncing;
        }
    }
}

/// The last successful sync this account's profile remembers from before.
pub fn set_last_synced(state: &SyncState, generation: u64, at: Option<i64>) {
    if let Ok(mut i) = state.inner.lock()
        && i.generation == Some(generation)
    {
        i.view.last_synced_at = at;
    }
}

pub fn set_offer(state: &SyncState, generation: u64, offer: Option<LocalData>) {
    if let Ok(mut i) = state.inner.lock()
        && i.generation == Some(generation)
        && i.view.state != SyncStatus::Deleted
    {
        i.view.merge_offer = offer;
    }
}

pub fn set_syncing(state: &SyncState, generation: u64) {
    if let Ok(mut i) = state.inner.lock()
        && i.generation == Some(generation)
        && i.view.state != SyncStatus::Offline
        && i.view.state != SyncStatus::Deleted
    {
        i.view.state = SyncStatus::Syncing;
    }
}

/// Sleeps until kicked or the next tick.
pub fn wait(state: &SyncState) {
    let Ok(guard) = state.inner.lock() else {
        return;
    };
    let mut guard = if guard.wake {
        guard
    } else {
        match state.cv.wait_timeout_while(guard, TICK, |i| !i.wake) {
            Ok((g, _)) => g,
            Err(_) => return,
        }
    };
    guard.wake = false;
}

impl SyncState {
    pub fn config(&self) -> &Result<Option<SyncConfig>, String> {
        &self.config
    }

    /// Signed in without a sync service: the view says so and still counts unsynced work.
    pub fn set_unconfigured(&self, message: String, pending: Option<i64>) {
        if let Ok(mut i) = self.inner.lock() {
            i.view.state = SyncStatus::Unconfigured;
            i.view.message = Some(message);
            if let Some(p) = pending {
                i.view.pending = p;
            }
        }
    }

    /// The unsynced count of a held account that isn't syncing (needs sign-in).
    pub fn set_held_pending(&self, pending: i64) {
        if let Ok(mut i) = self.inner.lock() {
            i.view.pending = pending;
        }
    }

    /// The service confirmed the account's deletion for this session generation.
    pub fn mark_deleted(&self, generation: u64) {
        if let Ok(mut i) = self.inner.lock()
            && i.generation == Some(generation)
        {
            i.view.state = SyncStatus::Deleted;
            i.view.merge_offer = None;
        }
    }
}
