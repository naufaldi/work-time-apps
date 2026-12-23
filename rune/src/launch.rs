//! The running app, put together: one data folder, the saved account's profile, one timer
//! (the shell's `TimerService`), one notification switch and sink, one Calendar and one
//! accounts service. `main` runs [`launch`] with the real system; tests build the same thing
//! with [`assemble`] over a temp folder, a test clock and recorded system services.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rune::{App, AppHandle};
use work_time_core::export::{Export, ExportFormat};
use work_time_core::model::{CmdResult, CommandError};
use work_time_core::profile;
use wt_shell::timer::{Clock, system_clock};
use wt_shell::{Running, ShellConfig, TimerHandle};

use crate::account::auth::{AuthConfig, AuthError, KeyringStore, TokenStore};
use crate::account::service::Downloads;
use crate::account::session::Session;
use crate::account::sync::SyncConfig;
use crate::account::{self, AccountUpdate, Accounts, Browser, EngineGate, Parts, Revoke};
use crate::calendar::Calendar;
use crate::limits::Limits;
use crate::notifications::Notifications;
use crate::updates::Updates;
use crate::wiring::{AppState, Services};

/// Everything a launch is made of that differs between the real app and a test.
pub struct Launch {
    pub data_dir: PathBuf,
    pub clock: Clock,
    pub notifications: Notifications,
    pub calendar: Calendar,
    pub limits: Limits,
    pub updates: Updates,
    pub auth: Result<AuthConfig, AuthError>,
    pub tokens: Box<dyn TokenStore>,
    pub sync: Result<Option<SyncConfig>, String>,
    pub downloads: Box<Downloads>,
}

impl Launch {
    /// The real system: the app data folder, the wall clock, the OS notification centre, the
    /// keychain and the configured Clerk, Google and sync service.
    pub fn system() -> Self {
        let data_dir = wt_shell::lifecycle::data_dir();
        let clock = wall_clock(&data_dir);
        Launch {
            notifications: Notifications::local(&data_dir),
            limits: Limits::local(&data_dir, clock.clone()),
            updates: Updates::local(&data_dir),
            data_dir,
            clock,
            calendar: Calendar::from_env(),
            auth: AuthConfig::from_env(),
            tokens: Box::new(KeyringStore {
                service: wt_shell::identity::APP_ID.into(),
            }),
            sync: SyncConfig::from_env(),
            downloads: Box::new(dirs::download_dir),
        }
    }
}

#[cfg(not(feature = "e2e-clock"))]
fn wall_clock(_: &std::path::Path) -> Clock {
    system_clock()
}

/// Test only (the `e2e-clock` feature, never in a release): `<data dir>/clock-offset-ms` moves
/// the clock, so the Linux real flow can pass 25 minutes in seconds.
#[cfg(feature = "e2e-clock")]
fn wall_clock(dir: &std::path::Path) -> Clock {
    let file = dir.join("clock-offset-ms");
    std::sync::Arc::new(move || {
        let offset = std::fs::read_to_string(&file)
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(0);
        system_clock()() + offset
    })
}

/// What [`assemble`] started besides the app; [`Launched::finish`] stops it after `run`.
pub struct Launched {
    pub running: Running,
    pub accounts: Accounts,
    pub calendar: Calendar,
}

impl Launched {
    /// After `App::run` returns: the quit step and the timer, then the background services.
    pub fn finish(self) {
        self.running.finish();
        self.accounts.stop();
        self.calendar.stop();
    }
}

/// Builds the window, its state and every service over one timer. Nothing is opened twice:
/// the profile is opened once on the timer thread, and the notification switch, Calendar and
/// accounts each exist once and are shared by the window and the services that need them.
pub fn assemble(launch: Launch) -> CmdResult<(App<AppState>, Launched)> {
    let Launch {
        data_dir,
        clock,
        notifications,
        calendar,
        limits,
        updates,
        auth,
        tokens,
        sync,
        downloads,
    } = launch;
    std::fs::create_dir_all(&data_dir).map_err(|e| {
        CommandError::Storage(format!("couldn't create {}: {e}", data_dir.display()))
    })?;
    let forget = {
        let calendar = calendar.clone();
        Box::new(move |dir: &Path| {
            calendar
                .service()
                .forget(dir)
                .map(|_| ())
                .map_err(|e| e.to_string())
        })
    };
    let (session, profile_dir) = Session::load(data_dir.clone(), auth, tokens, forget);

    let app = App::new(crate::app::spec()).on_key_capture(crate::app::activity_scroll_key);
    let handle = app.handle();
    let gate = Arc::new(TimerGate {
        timer: OnceLock::new(),
        clock: clock.clone(),
    });
    let accounts = Accounts::new(Parts {
        session,
        sync,
        engine: gate.clone(),
        browser: Arc::new(SystemBrowser {
            app: handle.clone(),
        }),
        calendar: Arc::new(CalendarSignOut {
            live: calendar.clone(),
            app: handle.clone(),
        }),
        downloads,
        publish: {
            let handle = handle.clone();
            Box::new(move |update: AccountUpdate| {
                handle.update_if(move |s: &mut AppState, _| {
                    account::receive(&mut s.account, update);
                    true
                });
            })
        },
    });
    let app = {
        let (notifications, calendar, updates, accounts) = (
            notifications.clone(),
            calendar.clone(),
            updates.clone(),
            accounts.clone(),
        );
        app.init(move || {
            let first = accounts.view();
            let mut state = AppState::new(Services {
                notifications,
                calendar,
                limits,
                updates,
                accounts: Some(accounts),
            });
            account::receive(&mut state.account, AccountUpdate::View(first));
            state
        })
    };
    let config = ShellConfig {
        data_dir,
        profile_dir,
        clock,
        alerts: Box::new(notifications.sink()),
    };
    let (app, running) = wt_shell::install(app, config)?;
    let _ = gate.timer.set(running.timer());
    accounts.start_worker();
    calendar.start_refresher();
    Ok((
        app,
        Launched {
            running,
            accounts,
            calendar,
        },
    ))
}

static UPDATES: OnceLock<Updates> = OnceLock::new();

/// The process's last step, after the timer has closed its data: starts the update the person
/// quit for. Rune ends the process here, so nothing after `App::run` would get to do it.
fn hand_over_to_update() {
    if let Some(update) = UPDATES.get().and_then(Updates::leaving_for) {
        let _ = update.hand_over();
    }
}

/// Runs the app with the real system.
pub fn launch() {
    if !wt_shell::identity::claim() {
        return;
    }
    if let Err(e) = crate::notifications::register_identity() {
        eprintln!("work-time: notifications identity: {e}");
    }
    let system = Launch::system();
    let _ = UPDATES.set(system.updates.clone());
    rune::fast_exit(hand_over_to_update);
    let (app, launched) = match assemble(system) {
        Ok(started) => started,
        Err(e) => {
            eprintln!("work-time: couldn't start: {e}");
            std::process::exit(1);
        }
    };
    app.run();
    launched.finish();
}

/// The accounts service's way into the one timer: every read and switch runs in the timer's
/// funnel, so a sign-in can never mix two profiles' data.
struct TimerGate {
    timer: OnceLock<TimerHandle>,
    clock: Clock,
}

const NOT_READY: &str = "Work Time is still opening. Try again in a moment.";

impl TimerGate {
    fn timer(&self) -> CmdResult<&TimerHandle> {
        self.timer
            .get()
            .ok_or_else(|| CommandError::NotAllowed(NOT_READY.into()))
    }
}

impl EngineGate for TimerGate {
    fn now(&self) -> i64 {
        (self.clock)()
    }
    fn blocker(&self) -> Option<&'static str> {
        let Ok(timer) = self.timer() else {
            return Some(NOT_READY);
        };
        timer
            .read_wait(|e, _| e.phase().ok().and_then(|p| profile::switch_blocker(&p)))
            .unwrap_or(Some(NOT_READY))
    }
    fn switch_profile(&self, dir: &Path) -> Result<(), CommandError> {
        let dir = dir.to_path_buf();
        self.timer()?
            .apply_wait(move |e, now| profile::switch_profile(e, &dir, now))
            .map(|_| ())
    }
    fn refresh(&self) {
        if let Ok(timer) = self.timer() {
            timer.apply(|_, _| Ok(Vec::new()));
        }
    }
    fn export(&self, format: ExportFormat) -> CmdResult<Export> {
        self.timer()?
            .read_wait(move |e, now| e.export(format, now))?
    }
}

/// Opens Clerk's page in the system browser from the window's thread. A failure to open it,
/// now or once the OS answers, ends that sign-in with the reason.
struct SystemBrowser {
    app: AppHandle<AppState>,
}

impl Browser for SystemBrowser {
    fn open(&self, url: &str, flow: u64) -> Result<(), AuthError> {
        let url = url.to_owned();
        self.app.update_if(move |s: &mut AppState, tx| {
            let Some(accounts) = s.accounts().cloned() else {
                return false;
            };
            let later = accounts.clone();
            let opened = tx.open_url_redacted_then(&url, move |_: &mut AppState, result, _| {
                if let Err(e) = result {
                    later.browser_failed(flow, &e.to_string());
                }
            });
            if let Err(e) = opened {
                accounts.browser_failed(flow, &e.to_string());
            }
            true
        });
        Ok(())
    }
}

/// What sign-out asks of Calendar: forget this profile's grant first, revoke it afterwards,
/// and draw only the new account's meetings.
struct CalendarSignOut {
    live: Calendar,
    app: AppHandle<AppState>,
}

impl account::Calendar for CalendarSignOut {
    fn forget_for_sign_out(&self, profile: &Path) -> Result<Option<Revoke>, String> {
        let pending = self.live.forget_for_sign_out(profile)?;
        let live = self.live.clone();
        Ok(pending.map(|p| -> Revoke {
            Box::new(move || {
                live.revoke_after_sign_out(Some(p));
            })
        }))
    }
    fn account_changed(&self) {
        self.app.update_if(|s: &mut AppState, _| s.follow_account());
    }
}
