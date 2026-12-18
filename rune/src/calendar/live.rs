//! The running side of Calendar, ported from main's `src-tauri/src/calendar/commands.rs`
//! (b0015af) without Tauri: which profile is active, the browser round trip on a worker thread,
//! the refresher (every 5 minutes, and on window focus at most every 30 s) and the sign-out
//! hand-off. Every change bumps a revision and wakes the window, which rebuilds its
//! token-free [`CalendarView`] in `poll` (see [`super::sync`]).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use rune::Waker;
use url::Url;

use super::CalendarError;
use super::config::CalendarConfig;
use super::google::{self, PendingConnect};
use super::oauth::{KeyringStore, TokenStore, Tokens};
use super::service::{CalendarService, CalendarView};

/// The credential-store service name: the app identifier, the same as the Tauri app's
/// `identifier` and the shell's `identity::APP_ID`, so a profile's Calendar grant stays the
/// same entry across the two builds.
pub const KEYRING_SERVICE: &str = "dev.naufaldi.worktime";

/// Now in epoch ms. The app passes the wall clock; tests pass their own.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

struct Shared {
    service: CalendarService,
    profile: Mutex<Option<PathBuf>>,
    revision: AtomicU64,
    waker: Mutex<Option<Waker>>,
    clock: Clock,
    stopped: AtomicBool,
}

/// One per app. Cloning shares it with worker threads.
#[derive(Clone)]
pub struct Calendar(Arc<Shared>);

impl std::fmt::Debug for Calendar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Calendar")
            .field("revision", &self.revision())
            .finish_non_exhaustive()
    }
}

/// A connect waiting for the browser. Dropping it closes the loopback listener.
pub struct Connecting {
    generation: u64,
    profile: PathBuf,
    config: CalendarConfig,
    pending: PendingConnect,
}

impl Connecting {
    /// The Google consent page to open. It carries the PKCE challenge and state, so it is only
    /// ever opened through `Tx::open_url_redacted`, which keeps it out of logs.
    pub fn browser_url(&self) -> &Url {
        &self.pending.browser_url
    }
}

/// A Calendar grant removed from this computer at sign-out, still to be revoked at Google.
pub struct PendingRevoke {
    tokens: Tokens,
    signout_seq: u64,
}

fn wall_clock() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Calendar {
    pub fn new(
        config: Result<CalendarConfig, CalendarError>,
        store: Box<dyn TokenStore>,
        clock: Clock,
    ) -> Self {
        Calendar(Arc::new(Shared {
            service: CalendarService::new(config, store),
            profile: Mutex::new(None),
            revision: AtomicU64::new(0),
            waker: Mutex::new(None),
            clock,
            stopped: AtomicBool::new(false),
        }))
    }

    /// The app's Calendar: config from the environment (or baked in at build time), grants in
    /// the OS credential store, the wall clock.
    pub fn from_env() -> Self {
        Self::new(
            CalendarConfig::from_env(),
            Box::new(KeyringStore {
                service: KEYRING_SERVICE.into(),
            }),
            Arc::new(wall_clock),
        )
    }

    pub fn service(&self) -> &CalendarService {
        &self.0.service
    }

    pub fn now(&self) -> i64 {
        (self.0.clock)()
    }

    /// Wakes the window after a change made on another thread.
    pub fn set_waker(&self, waker: Waker) {
        *self.0.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    /// The signed-in account's profile folder, or `None` while no account is signed in
    /// (P20: Calendar belongs to the app account; signed out it makes no calls). Changing it
    /// invalidates every connect and fetch started for the previous profile.
    pub fn set_profile(&self, profile: Option<PathBuf>) {
        {
            let mut p = self.profile_lock();
            if *p == profile {
                return;
            }
            *p = profile;
            let _ = self.0.service.view(p.as_deref(), self.now());
        }
        self.publish();
    }

    /// Held while the service is told which profile is active, so a worker that read the
    /// profile can never act on it after another account signed in.
    fn profile_lock(&self) -> std::sync::MutexGuard<'_, Option<PathBuf>> {
        self.0
            .profile
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn profile(&self) -> Option<PathBuf> {
        self.profile_lock().clone()
    }

    /// Grows with every change the window should draw.
    pub fn revision(&self) -> u64 {
        self.0.revision.load(Ordering::SeqCst)
    }

    /// What the window may show for the active profile. Never carries a token.
    pub fn view(&self) -> CalendarView {
        let p = self.profile_lock();
        self.0.service.view(p.as_deref(), self.now())
    }

    fn publish(&self) {
        self.0.revision.fetch_add(1, Ordering::SeqCst);
        let waker = self
            .0
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = waker {
            wake();
        }
    }

    /// Starts a connect and opens its loopback listener. `Ok(None)` when one is already
    /// waiting for the browser.
    pub fn begin_connect(&self) -> Result<Option<Connecting>, CalendarError> {
        let svc = &self.0.service;
        let (profile, generation) = {
            let p = self.profile_lock();
            let Some(profile) = p.clone() else {
                return Err(CalendarError::SignedOut);
            };
            let Some(generation) = svc.begin_connect(Some(&profile))? else {
                return Ok(None);
            };
            (profile, generation)
        };
        let config = svc.config()?;
        let pending = match google::begin(&config, None) {
            Ok(p) => p,
            Err(e) => {
                svc.fail_connect(&profile, generation, e.clone());
                self.publish();
                return Err(e);
            }
        };
        self.publish();
        Ok(Some(Connecting {
            generation,
            profile,
            config,
            pending,
        }))
    }

    /// The browser could not be opened: the connect ends with that said.
    pub fn browser_failed(&self, generation: u64, profile: &Path, reason: String) {
        self.0.service.fail_connect(
            profile,
            generation,
            CalendarError::Network(format!("couldn't open the browser ({reason})")),
        );
        self.publish();
    }

    /// Waits for the browser on a worker thread, then stores the grant (only if the connect
    /// is still current) and fetches. Returns the connect's generation and profile, so a
    /// browser that fails to open can end exactly this connect.
    pub fn finish_in_background(&self, c: Connecting) -> (u64, PathBuf) {
        let ids = (c.generation, c.profile.clone());
        let me = self.clone();
        std::thread::spawn(move || {
            let svc = &me.0.service;
            let stale = || !svc.is_current(c.generation);
            let result = c
                .pending
                .wait(&stale, google::CONNECT_TIMEOUT)
                .and_then(|code| {
                    if stale() {
                        return Err(CalendarError::Cancelled);
                    }
                    google::exchange(&c.config, &c.pending, &code, me.now())
                });
            let ok = svc
                .finish_connect(&c.profile, c.generation, result, me.now())
                .is_ok();
            me.publish();
            if ok {
                me.refresh(true);
            }
        });
        ids
    }

    pub fn cancel(&self) {
        self.0.service.cancel();
        self.publish();
    }

    /// Stops all reads and forgets the meetings. Sign-in, sync and the timer are untouched.
    pub fn disconnect(&self) -> Result<(), CalendarError> {
        let result = {
            let p = self.profile_lock();
            let Some(profile) = p.as_deref() else {
                return Ok(());
            };
            self.0.service.disconnect(profile)
        };
        self.publish();
        result
    }

    /// Fetches when due and publishes the result. Never runs two fetches at once. Blocks on
    /// the network, so call it off the window thread.
    pub fn refresh(&self, on_focus: bool) {
        let svc = &self.0.service;
        let ticket = {
            let p = self.profile_lock();
            svc.begin_fetch(p.as_deref(), self.now(), on_focus)
        };
        let Some(ticket) = ticket else {
            return;
        };
        let Ok(config) = svc.config() else {
            return;
        };
        let generation = ticket.generation;
        let outcome = CalendarService::run_fetch(&config, &ticket, self.now(), &|| {
            svc.is_current(generation)
        });
        svc.complete_fetch(ticket, outcome, self.now());
        self.publish();
    }

    /// The window came back to the front: a fetch at most every 30 s, off the window thread.
    pub fn refresh_in_background(&self) {
        let me = self.clone();
        std::thread::spawn(move || me.refresh(true));
    }

    /// Checks once a second whether a 5-minute refresh is due, until [`Calendar::stop`].
    pub fn start_refresher(&self) -> JoinHandle<()> {
        let me = self.clone();
        std::thread::spawn(move || {
            while !me.0.stopped.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1000));
                if me.0.stopped.load(Ordering::SeqCst) {
                    break;
                }
                me.refresh(false);
            }
        })
    }

    /// Ends the refresher (app quit).
    pub fn stop(&self) {
        self.0.stopped.store(true, Ordering::SeqCst);
    }

    /// App sign-out (US-130), before the sign-out is recorded: the account's Calendar token
    /// and meetings leave this computer and any in-flight connect or fetch is invalidated. An
    /// error stops the sign-out with nothing changed.
    pub fn forget_for_sign_out(&self, profile: &Path) -> Result<Option<PendingRevoke>, String> {
        let found = self.0.service.forget(profile).map_err(|e| e.to_string())?;
        self.publish();
        Ok(found.map(|(tokens, signout_seq)| PendingRevoke {
            tokens,
            signout_seq,
        }))
    }

    /// After a completed sign-out: revokes the grant at Google, best effort, on a worker
    /// thread. If Google can't be reached, the signed-out app says access may stay active,
    /// until another account signs in.
    pub fn revoke_after_sign_out(&self, pending: Option<PendingRevoke>) -> Option<JoinHandle<()>> {
        let pending = pending?;
        let config = self.0.service.config().ok()?;
        let me = self.clone();
        Some(std::thread::spawn(move || {
            if google::revoke(&config, &pending.tokens).is_ok() {
                return;
            }
            let shown = me.0.service.set_notice(
                pending.signout_seq,
                "Couldn't reach Google, so the signed-out account's Calendar access may stay active in its Google Account. It can be removed from that account's third-party access page.".into(),
            );
            if shown {
                me.publish();
            }
        }))
    }
}
