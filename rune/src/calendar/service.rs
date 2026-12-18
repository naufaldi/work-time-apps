//! The Calendar connection state for the active profile, with no window or threads so it can be
//! tested. Ported from main's `src-tauri/src/calendar/service.rs` (b0015af).
//! Every connect, cancel, disconnect, revoke and profile change bumps a generation; a browser
//! round trip or fetch that started under an older generation, or for another profile, is
//! dropped before it touches the token store or the cache.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use super::CalendarError;
use super::config::CalendarConfig;
use super::filter::{self, CachedMeeting, Meeting};
use super::google::{self, GoogleAccount, ListError};
use super::oauth::{TokenStore, Tokens};
use super::store::{self, Cache, Connection};

pub const PERIOD_MS: i64 = 5 * 60_000;
pub const FOCUS_MIN_MS: i64 = 30_000;
const DISCONNECTED: &str = "Disconnected. Work Time stopped reading your calendar and cleared its meetings from this computer. To remove its access completely, use your Google Account's third-party access page.";

/// What the renderer may know. Never carries a token.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CalendarView {
    /// unavailable · signedOut · notConnected · pending · connected
    pub status: &'static str,
    /// Grows with every connect, disconnect and profile change; the renderer ignores a view
    /// older than one it already shows.
    pub epoch: u64,
    pub email: Option<String>,
    pub meetings: Vec<Meeting>,
    pub fetched_at_ms: Option<i64>,
    /// The last refresh failed (offline, Google unreachable); the list is from `fetched_at_ms`.
    pub stale: bool,
    pub message: Option<String>,
}

#[derive(Default)]
struct Inner {
    profile: Option<PathBuf>,
    pending: bool,
    /// The generation of the one fetch in flight; only that fetch's completion frees it.
    fetching: Option<u64>,
    stale: bool,
    message: Option<String>,
    /// A sign-out warning, shown only until another account signs in.
    notice: Option<String>,
    signout_seq: u64,
    last_attempt_ms: Option<i64>,
}

pub struct CalendarService {
    config: Result<CalendarConfig, CalendarError>,
    store: Box<dyn TokenStore>,
    inner: Mutex<Inner>,
    generation: AtomicU64,
    /// Held across every write to the token store or cache so they never interleave.
    transition: Mutex<()>,
}

/// A fetch that started under one generation and profile.
pub struct FetchTicket {
    pub generation: u64,
    pub profile: PathBuf,
    pub tokens: Tokens,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FetchOutcome {
    Fetched {
        meetings: Vec<CachedMeeting>,
        renewed: Option<Tokens>,
    },
    Offline(String),
    Revoked,
    /// Disconnect, sign-out or a profile change made the fetch stale; it stopped before its
    /// next network step.
    Dropped,
}

fn expired(t: &Tokens, now_ms: i64) -> bool {
    t.expires_at.is_some_and(|e| e - 60_000 <= now_ms)
}

impl CalendarService {
    pub fn new(config: Result<CalendarConfig, CalendarError>, store: Box<dyn TokenStore>) -> Self {
        Self {
            config,
            store,
            inner: Mutex::new(Inner::default()),
            generation: AtomicU64::new(0),
            transition: Mutex::new(()),
        }
    }

    pub fn config(&self) -> Result<CalendarConfig, CalendarError> {
        self.config.clone()
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.generation() == generation
    }

    fn bump(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Resets everything transient when the active profile changes, and invalidates any
    /// connect or fetch that started under the previous one.
    /// \`None\` means no app account is signed in: Calendar is unavailable and makes no calls.
    fn follow(&self, i: &mut Inner, profile: Option<&Path>) {
        if i.profile.as_deref() != profile {
            self.bump();
            let signed_out = profile.is_none();
            let (notice, seq) = (i.notice.take(), i.signout_seq);
            *i = Inner {
                profile: profile.map(Path::to_path_buf),
                notice: if signed_out { notice } else { None },
                signout_seq: if signed_out { seq } else { seq + 1 },
                ..Inner::default()
            };
        }
    }

    /// The connection and its token, only when both exist for this profile.
    pub fn connection(&self, profile: &Path) -> Option<(Connection, Tokens)> {
        let c = store::read_connection(profile)?;
        let t = self.store.load(&store::token_key(profile)).ok().flatten()?;
        Some((c, t))
    }

    pub fn view(&self, profile: Option<&Path>, now_ms: i64) -> CalendarView {
        let (pending, stale, message, epoch) = match self.inner.lock() {
            Ok(mut i) => {
                self.follow(&mut i, profile);
                (
                    i.pending,
                    i.stale,
                    i.message.clone().or_else(|| i.notice.clone()),
                    self.generation(),
                )
            }
            Err(_) => (false, false, None, self.generation()),
        };
        let empty = |status, message| CalendarView {
            status,
            epoch,
            email: None,
            meetings: Vec::new(),
            fetched_at_ms: None,
            stale: false,
            message,
        };
        if let Err(e) = &self.config {
            return empty("unavailable", Some(e.to_string()));
        }
        let Some(profile) = profile else {
            return empty("signedOut", message);
        };
        let connection = self.connection(profile);
        let cache = connection.as_ref().and_then(|_| store::read_cache(profile));
        let status = match (&connection, pending) {
            (_, true) => "pending",
            (Some(_), false) => "connected",
            (None, false) => "notConnected",
        };
        CalendarView {
            status,
            epoch,
            email: connection.and_then(|(c, _)| c.email),
            meetings: cache
                .as_ref()
                .map(|c| filter::upcoming(&c.meetings, now_ms))
                .unwrap_or_default(),
            fetched_at_ms: cache.map(|c| c.fetched_at_ms),
            stale: stale && status == "connected",
            message,
        }
    }

    /// Marks a connect as pending and returns its generation; `None` when one is already open.
    pub fn begin_connect(&self, profile: Option<&Path>) -> Result<Option<u64>, CalendarError> {
        self.config.as_ref().map_err(Clone::clone)?;
        let mut i = self
            .inner
            .lock()
            .map_err(|_| CalendarError::Storage("calendar unavailable".into()))?;
        self.follow(&mut i, profile);
        if profile.is_none() {
            return Err(CalendarError::SignedOut);
        }
        if i.pending {
            return Ok(None);
        }
        i.pending = true;
        i.message = None;
        i.notice = None;
        Ok(Some(self.bump()))
    }

    /// Stores a finished connect, only if it is still current for this profile.
    pub fn finish_connect(
        &self,
        profile: &Path,
        generation: u64,
        result: Result<(Tokens, GoogleAccount), CalendarError>,
        now_ms: i64,
    ) -> Result<(), CalendarError> {
        let _t = self
            .transition
            .lock()
            .map_err(|_| CalendarError::Storage("calendar unavailable".into()))?;
        let mut i = self
            .inner
            .lock()
            .map_err(|_| CalendarError::Storage("calendar unavailable".into()))?;
        if !self.is_current(generation) || i.profile.as_deref() != Some(profile) {
            return Err(CalendarError::Cancelled);
        }
        i.pending = false;
        let (tokens, account) = match result {
            Ok(r) => r,
            Err(e) => {
                i.message = Some(e.to_string());
                return Err(e);
            }
        };
        let stored = store::clear(profile)
            .map_err(CalendarError::Storage)
            .and_then(|_| {
                self.store
                    .save(&store::token_key(profile), &tokens)
                    .map_err(|e| CalendarError::Storage(e.to_string()))
            })
            .and_then(|_| {
                store::write_connection(
                    profile,
                    &Connection {
                        sub: account.sub,
                        email: account.email,
                        connected_at_ms: now_ms,
                    },
                )
                .map_err(CalendarError::Storage)
            });
        if let Err(e) = stored {
            let _ = self.store.delete(&store::token_key(profile));
            let _ = store::clear(profile);
            i.message = Some(e.to_string());
            return Err(e);
        }
        i.message = None;
        i.stale = false;
        i.last_attempt_ms = None;
        Ok(())
    }

    /// A connect that could not hand off to the browser: ends it with `error` shown and stops
    /// its loopback wait, only if it is still current for this profile.
    pub fn fail_connect(&self, profile: &Path, generation: u64, error: CalendarError) {
        let Ok(_t) = self.transition.lock() else {
            return;
        };
        let Ok(mut i) = self.inner.lock() else {
            return;
        };
        if !self.is_current(generation) || i.profile.as_deref() != Some(profile) {
            return;
        }
        self.bump();
        i.pending = false;
        i.message = Some(error.to_string());
    }

    pub fn cancel(&self) {
        let _t = self.transition.lock();
        self.bump();
        if let Ok(mut i) = self.inner.lock()
            && i.pending
        {
            i.pending = false;
            i.message = Some(CalendarError::Cancelled.to_string());
        }
    }

    /// Stops all reads and forgets the meetings. Sign-in, sync and the timer are untouched.
    pub fn disconnect(&self, profile: &Path) -> Result<(), CalendarError> {
        let _t = self.transition.lock();
        self.bump();
        let deleted = self
            .store
            .delete(&store::token_key(profile))
            .map_err(|e| CalendarError::Storage(e.to_string()));
        let cleared = store::clear(profile).map_err(CalendarError::Storage);
        if let Ok(mut i) = self.inner.lock() {
            self.follow(&mut i, Some(profile));
            i.pending = false;
            i.fetching = None;
            i.stale = false;
            i.message = Some(match (&deleted, &cleared) {
                (Ok(()), Ok(())) => DISCONNECTED.to_string(),
                (Err(e), _) | (_, Err(e)) => e.to_string(),
            });
        }
        deleted.and(cleared)
    }

    /// App sign-out, before the sign-out is recorded: removes a profile's Calendar token and
    /// cache and, once the token is gone, invalidates any connect or fetch for it. A deletion
    /// failure is returned so the sign-out can stop with nothing changed. Returns the token to revoke at Google and the
    /// sign-out sequence a later warning must match.
    pub fn forget(&self, profile: &Path) -> Result<Option<(Tokens, u64)>, CalendarError> {
        let _t = self
            .transition
            .lock()
            .map_err(|_| CalendarError::Storage("calendar unavailable".into()))?;
        let key = store::token_key(profile);
        let tokens = self
            .store
            .load(&key)
            .map_err(|e| CalendarError::Storage(e.to_string()))?;
        self.store
            .delete(&key)
            .map_err(|e| CalendarError::Storage(e.to_string()))?;
        self.bump();
        store::clear(profile).map_err(CalendarError::Storage)?;
        let mut i = self
            .inner
            .lock()
            .map_err(|_| CalendarError::Storage("calendar unavailable".into()))?;
        if i.profile.as_deref() == Some(profile) {
            i.pending = false;
            i.fetching = None;
            i.stale = false;
        }
        i.notice = None;
        i.signout_seq += 1;
        Ok(tokens.map(|t| (t, i.signout_seq)))
    }

    /// Shows a sign-out warning, unless another account has signed in since that sign-out.
    pub fn set_notice(&self, signout_seq: u64, notice: String) -> bool {
        let Ok(mut i) = self.inner.lock() else {
            return false;
        };
        if i.signout_seq != signout_seq || i.profile.is_some() {
            return false;
        }
        i.notice = Some(notice);
        true
    }

    /// Claims a fetch when one is due: every 5 minutes, or on focus at most every 30 s. Waits
    /// for any connect, disconnect or sign-out that is changing the stored grant, so no read is
    /// admitted with a grant that is being removed.
    pub fn begin_fetch(
        &self,
        profile: Option<&Path>,
        now_ms: i64,
        on_focus: bool,
    ) -> Option<FetchTicket> {
        self.config.as_ref().ok()?;
        let _t = self.transition.lock().ok()?;
        let mut i = self.inner.lock().ok()?;
        self.follow(&mut i, profile);
        let profile = profile?;
        if i.pending || i.fetching.is_some() {
            return None;
        }
        let gap = if on_focus { FOCUS_MIN_MS } else { PERIOD_MS };
        if i.last_attempt_ms.is_some_and(|last| now_ms - last < gap) {
            return None;
        }
        let (_, tokens) = self.connection(profile)?;
        i.fetching = Some(self.generation());
        i.last_attempt_ms = Some(now_ms);
        Some(FetchTicket {
            generation: self.generation(),
            profile: profile.to_path_buf(),
            tokens,
        })
    }

    /// The network part of a fetch: renew the token when needed, then list events. A 401
    /// gets one renewal; \`invalid_grant\` means the grant is gone. Offline is never revoked.
    /// \`current\` is checked before every network step, so a fetch made stale by Disconnect,
    /// sign-out or a profile change makes no further calls.
    pub fn run_fetch(
        cfg: &CalendarConfig,
        ticket: &FetchTicket,
        now_ms: i64,
        current: &dyn Fn() -> bool,
    ) -> FetchOutcome {
        let mut tokens = ticket.tokens.clone();
        let mut renewed = None;
        let renew = |t: &Tokens| {
            if !current() {
                return Err(CalendarError::Cancelled);
            }
            google::refresh(cfg, t, now_ms)
        };
        let failed = |e: CalendarError| match e {
            CalendarError::Revoked => FetchOutcome::Revoked,
            CalendarError::Cancelled => FetchOutcome::Dropped,
            e => FetchOutcome::Offline(e.to_string()),
        };
        if expired(&tokens, now_ms) {
            match renew(&tokens) {
                Ok(t) => {
                    tokens = t.clone();
                    renewed = Some(t);
                }
                Err(e) => return failed(e),
            }
        }
        let end = filter::window_end(now_ms);
        let mut listed = google::list_events(cfg, &tokens.access_token, now_ms, end, current);
        if matches!(listed, Err(ListError::Unauthorized)) && renewed.is_none() {
            match renew(&tokens) {
                Ok(t) => {
                    listed = google::list_events(cfg, &t.access_token, now_ms, end, current);
                    renewed = Some(t);
                }
                Err(e) => return failed(e),
            }
        }
        match listed {
            Ok(events) => FetchOutcome::Fetched {
                meetings: filter::meetings(&events, now_ms),
                renewed,
            },
            Err(ListError::Unauthorized) => FetchOutcome::Revoked,
            Err(ListError::Stale) => FetchOutcome::Dropped,
            Err(ListError::Failed(e)) => FetchOutcome::Offline(e.to_string()),
        }
    }

    /// Applies a fetch result only if its generation and profile are still current and the
    /// grant is still stored. A finished fetch frees the slot it holds (even after a
    /// generation change), never one a newer fetch took. Returns
    /// whether anything was written.
    pub fn complete_fetch(&self, ticket: FetchTicket, outcome: FetchOutcome, now_ms: i64) -> bool {
        let Ok(_t) = self.transition.lock() else {
            return false;
        };
        let Ok(mut i) = self.inner.lock() else {
            return false;
        };
        let same_profile = i.profile.as_deref() == Some(ticket.profile.as_path());
        if same_profile && i.fetching == Some(ticket.generation) {
            i.fetching = None;
        }
        let current = same_profile && self.is_current(ticket.generation);
        let key = store::token_key(&ticket.profile);
        if !current || !matches!(self.store.load(&key), Ok(Some(_))) {
            return false;
        }
        match outcome {
            FetchOutcome::Fetched { meetings, renewed } => {
                if let Some(t) = renewed {
                    let _ = self.store.save(&key, &t);
                }
                let cache = Cache {
                    meetings: filter::keep(&meetings, now_ms),
                    fetched_at_ms: now_ms,
                };
                if store::write_cache(&ticket.profile, &cache).is_err() {
                    i.stale = true;
                    return false;
                }
                i.stale = false;
                i.message = None;
                true
            }
            FetchOutcome::Offline(_) => {
                i.stale = true;
                false
            }
            FetchOutcome::Dropped => false,
            FetchOutcome::Revoked => {
                self.bump();
                let _ = self.store.delete(&key);
                let _ = store::clear(&ticket.profile);
                i.stale = false;
                i.message = Some(CalendarError::Revoked.to_string());
                true
            }
        }
    }
}
