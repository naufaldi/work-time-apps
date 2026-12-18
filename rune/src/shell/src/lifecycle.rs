//! Wiring the shell into the Rune app: open the profile, start the one timer, attach the state,
//! and the app-level hooks for hide/reopen, quit, sleep/wake and the tray.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{App, ClockChangeKind, PowerEvent, QuitReason, QuitResponse, Tx};
use work_time_core::mini::MiniPrefs;
use work_time_core::model::CmdResult;
use work_time_core::profile;

use crate::Host;
use crate::desktop::{Desktop, RuneDesktop};
use crate::identity::APP_ID;
use crate::timer::{AlertSink, Clock, Published, TimerHandle, TimerService, system_clock};
use crate::tray::{self, NativeTray};

/// Where the shell keeps its data, and where claimed alerts go.
pub struct ShellConfig {
    /// Per-computer files: `mini-window.json`, and the profiles folder.
    pub data_dir: PathBuf,
    /// The profile folder whose database the timer opens.
    pub profile_dir: PathBuf,
    pub clock: Clock,
    /// The notification adapter. Launch alerts reach it first, once.
    pub alerts: Box<dyn AlertSink>,
}

impl ShellConfig {
    /// The local (signed-out) profile under `data_dir`, on the wall clock.
    pub fn local(data_dir: PathBuf, alerts: Box<dyn AlertSink>) -> Self {
        Self {
            profile_dir: profile::local_profile(&data_dir),
            data_dir,
            clock: system_clock(),
            alerts,
        }
    }
}

/// The app data folder: `WORK_TIME_DATA_DIR` when set, else the platform's per-user app data
/// folder named by the app id (where the Tauri app keeps it).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("WORK_TIME_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".local").join("share")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join(APP_ID)
}

/// What [`install`] started; call [`Running::finish`] after `App::run` returns.
pub struct Running {
    service: TimerService,
    timer: TimerHandle,
    tray: Arc<NativeTray>,
}

impl Running {
    /// The one timer, for the services that reach the engine from other threads (accounts).
    pub fn timer(&self) -> TimerHandle {
        self.timer.clone()
    }

    /// Runs the quit step if the app ended without one, takes the tray icon down, and waits for
    /// the timer thread.
    pub fn finish(self) {
        self.timer.quit();
        self.tray.remove();
        drop(self.timer);
        self.service.join();
    }
}

/// Opens the profile, starts the timer and wires the shell into `app`. The app keeps running
/// with its windows closed (they hide), and installs these hooks: `on_reopen`, `on_power`,
/// `on_clock_change`, `on_quit_request_with_reason`, `on_quit` and `on_ready` (the tray).
pub fn install<S: Host>(app: App<S>, config: ShellConfig) -> CmdResult<(App<S>, Running)> {
    let ShellConfig {
        data_dir,
        profile_dir,
        clock,
        alerts,
    } = config;
    std::fs::create_dir_all(&data_dir).map_err(|e| {
        work_time_core::model::CommandError::Storage(format!(
            "couldn't create {}: {e}",
            data_dir.display()
        ))
    })?;
    let prefs = Arc::new(MiniPrefs::load(&data_dir));

    let handle = app.handle();
    let desktop: Arc<dyn Desktop> = Arc::new(RuneDesktop::new(handle.clone(), prefs.clone()));
    let native_tray = Arc::new(NativeTray::default());
    let publish = {
        let handle = handle.clone();
        let native_tray = native_tray.clone();
        Box::new(move |p: Published| {
            if let Published::Snapshot(snap) = &p {
                tray::publish(native_tray.as_ref(), snap);
            }
            handle.update_if(move |s: &mut S, tx| s.published(p, tx));
        })
    };
    let open = {
        let clock = clock.clone();
        move || profile::open_profile(&profile_dir, clock())
    };
    let (service, timer) = TimerService::open(open, clock, alerts, publish, desktop.clone());
    {
        let (timer, desktop, prefs) = (timer.clone(), desktop.clone(), prefs.clone());
        handle.update(move |s: &mut S, _| s.shell_mut().attach(timer, desktop, prefs));
    }

    let created = AtomicBool::new(false);
    let ready = {
        let (timer, desktop, native_tray) = (timer.clone(), desktop.clone(), native_tray.clone());
        move |_: &rune::WindowHandle| {
            if rune::is_headless() || created.swap(true, Ordering::AcqRel) {
                return;
            }
            if let Err(e) = native_tray.create(APP_ID, timer.clone(), desktop.clone()) {
                eprintln!("work-time: tray unavailable: {e}");
            }
        }
    };
    let app = app
        .keep_running()
        .on_reopen(on_reopen::<S>)
        .on_power(on_power::<S>)
        .on_clock_change(on_clock_change::<S>)
        .on_quit_request_with_reason(on_quit_request::<S>)
        .on_quit(on_quit::<S>)
        .on_ready(ready);
    Ok((
        app,
        Running {
            service,
            timer,
            tray: native_tray,
        },
    ))
}

/// Launching the app again (second instance, Dock, desktop entry) brings the main window back,
/// never the mini window alone.
pub fn on_reopen<S: Host>(s: &mut S, _: bool, _: &mut Tx) -> bool {
    s.shell().show_main();
    true
}

/// After a wake (or unlock), reconcile now: a focus that ran past the gap threshold while the
/// computer slept becomes the keep/discard question, and due ends fire once.
pub fn on_power<S: Host>(s: &mut S, event: PowerEvent, _: &mut Tx) {
    if matches!(
        event,
        PowerEvent::DidWake { .. } | PowerEvent::ScreenUnlocked | PowerEvent::SessionActive
    ) && let Some(timer) = s.shell().timer()
    {
        timer.reconcile();
    }
}

/// A wall-clock, time-zone or sleep boundary change: reconcile at once.
pub fn on_clock_change<S: Host>(s: &mut S, _: ClockChangeKind, _: &mut Tx) {
    if let Some(timer) = s.shell().timer() {
        timer.reconcile();
    }
}

/// Quit asks first during a focus (P7); every other phase quits right away. The timer decides
/// on its own thread ([`crate::timer::Timer::quit_request`]), so this never waits on it: the
/// request is deferred, and the timer then opens the question or quits. The OS ending the
/// session quits at once.
pub fn on_quit_request<S: Host>(s: &mut S, reason: QuitReason, _: &mut Tx) -> QuitResponse {
    if reason == QuitReason::SessionEnd {
        return QuitResponse::Quit;
    }
    match s.shell().timer() {
        Some(timer) if timer.request_quit() => QuitResponse::Defer,
        _ => QuitResponse::Quit,
    }
}

/// The quit step: closes an Outside-cycle gap, then stops the timer.
pub fn on_quit<S: Host>(s: &mut S, _: &mut Tx) {
    if let Some(timer) = s.shell().timer() {
        timer.quit();
    }
}
