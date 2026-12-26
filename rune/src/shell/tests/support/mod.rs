//! Shared pieces for the shell's tests: a host state, a real engine on a throwaway folder, a
//! settable clock, and recorders standing in for the OS windows, tray and notifications.
#![allow(
    dead_code,
    reason = "shared helpers are used by only some shell test binaries"
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use work_time_core::mini::MiniPrefs;
use work_time_core::model::{Alert, Snapshot};
use work_time_core::profile;
use work_time_core::tray::{TrayIconKind, TrayView};
use wt_shell::desktop::Desktop;
use wt_shell::timer::{Published, Timer, TimerHandle, TimerService};
use wt_shell::tray::TrayPort;
use wt_shell::{AlertSink, Host, Shell};

pub const MIN: i64 = 60_000;
/// 2026-12-17 09:00 UTC.
pub const T0: i64 = 1_797_498_000_000;

#[derive(Default)]
pub struct App {
    pub shell: Shell,
}

impl Host for App {
    fn shell(&self) -> &Shell {
        &self.shell
    }
    fn shell_mut(&mut self) -> &mut Shell {
        &mut self.shell
    }
}

pub fn temp_dir(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "wt-shell-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[derive(Clone)]
pub struct FakeClock(pub Arc<AtomicI64>);

impl FakeClock {
    pub fn at(ms: i64) -> Self {
        Self(Arc::new(AtomicI64::new(ms)))
    }
    pub fn set(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }
    pub fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
    pub fn clock(&self) -> wt_shell::timer::Clock {
        let c = self.0.clone();
        Arc::new(move || c.load(Ordering::SeqCst))
    }
}

/// The notification adapter's side: every alert it was handed, each recorded as sent.
#[derive(Clone, Default)]
pub struct Alerts(pub Arc<Mutex<Vec<String>>>);

impl Alerts {
    pub fn keys(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl AlertSink for Alerts {
    fn deliver(&mut self, alerts: &[Alert]) -> Vec<(String, &'static str)> {
        let mut seen = self.0.lock().unwrap();
        alerts
            .iter()
            .map(|a| {
                seen.push(a.key().to_string());
                (a.key().to_string(), "sent")
            })
            .collect()
    }
}

/// What the shell asked of the windows.
#[derive(Default)]
pub struct Windows {
    pub show_main: AtomicUsize,
    pub open_mini: AtomicUsize,
    pub on_top: Mutex<Vec<bool>>,
    pub quit: AtomicUsize,
    pub asked_quit: AtomicUsize,
    pub quit_now: AtomicUsize,
}

impl Desktop for Windows {
    fn show_main(&self) {
        self.show_main.fetch_add(1, Ordering::SeqCst);
    }
    fn open_mini(&self) {
        self.open_mini.fetch_add(1, Ordering::SeqCst);
    }
    fn set_mini_on_top(&self, on: bool) {
        self.on_top.lock().unwrap().push(on);
    }
    fn request_quit(&self) {
        self.quit.fetch_add(1, Ordering::SeqCst);
    }
    fn ask_quit(&self) {
        self.asked_quit.fetch_add(1, Ordering::SeqCst);
    }
    fn quit_now(&self) {
        self.quit_now.fetch_add(1, Ordering::SeqCst);
    }
}

impl Windows {
    pub fn shown(&self) -> usize {
        self.show_main.load(Ordering::SeqCst)
    }

    /// Waits (up to 5 s) for the main window to have been asked to show `n` times.
    pub fn shown_at_least(&self, n: usize) -> usize {
        settle_count(&self.show_main, n)
    }

    /// Waits (up to 5 s) for the quit question to have been opened `n` times.
    pub fn asked_quit_at_least(&self, n: usize) -> usize {
        settle_count(&self.asked_quit, n)
    }

    /// Waits (up to 5 s) for the app to have been told to quit `n` times.
    pub fn quit_now_at_least(&self, n: usize) -> usize {
        settle_count(&self.quit_now, n)
    }
}

fn settle_count(counter: &AtomicUsize, n: usize) -> usize {
    for _ in 0..500 {
        if counter.load(Ordering::SeqCst) >= n {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    counter.load(Ordering::SeqCst)
}

/// The tray as the person sees it.
#[derive(Default)]
pub struct TrayShown(pub Mutex<Option<(TrayView, TrayIconKind)>>);

impl TrayPort for TrayShown {
    fn show(&self, view: &TrayView, icon: TrayIconKind) {
        *self.0.lock().unwrap() = Some((view.clone(), icon));
    }
}

impl TrayShown {
    pub fn view(&self) -> TrayView {
        self.0.lock().unwrap().clone().expect("tray never shown").0
    }
}

/// A running shell over a real engine: the timer thread, the state the windows read, and what
/// reached the tray, the windows and the notification adapter.
pub struct Rig {
    pub dir: PathBuf,
    pub clock: FakeClock,
    pub alerts: Alerts,
    pub windows: Arc<Windows>,
    pub tray: Arc<TrayShown>,
    pub timer: TimerHandle,
    pub service: Option<TimerService>,
    pub inbox: Receiver<Published>,
    pub prefs: Arc<MiniPrefs>,
}

impl Rig {
    pub fn start(name: &str, now: i64) -> Rig {
        Self::start_in(temp_dir(name), now)
    }

    pub fn start_in(dir: PathBuf, now: i64) -> Rig {
        let clock = FakeClock::at(now);
        let (engine, launch) = profile::open_profile(&profile::local_profile(&dir), now).unwrap();
        let alerts = Alerts::default();
        let windows = Arc::new(Windows::default());
        let tray = Arc::new(TrayShown::default());
        let (tx, inbox) = mpsc::channel();
        let tray_for_publish = tray.clone();
        let publish = Box::new(move |p: Published| {
            if let Published::Snapshot(s) = &p {
                wt_shell::tray::publish(tray_for_publish.as_ref(), s);
            }
            let _ = tx.send(p);
        });
        let timer = Timer::new(
            engine,
            clock.clock(),
            Box::new(alerts.clone()),
            publish,
            windows.clone(),
        );
        let (service, handle) = TimerService::start(timer, launch);
        let prefs = Arc::new(MiniPrefs::load(&dir));
        let rig = Rig {
            dir,
            clock,
            alerts,
            windows,
            tray,
            timer: handle,
            service: Some(service),
            inbox,
            prefs,
        };
        rig.next();
        rig
    }

    /// The next publication (the windows' next update).
    pub fn next(&self) -> Snapshot {
        match self
            .inbox
            .recv_timeout(Duration::from_secs(5))
            .expect("no publication")
        {
            Published::Snapshot(s) => *s,
            Published::Failed(e) => panic!("command failed: {e}"),
        }
    }

    /// Waits until a publication matches.
    pub fn until(&self, f: impl Fn(&Snapshot) -> bool) -> Snapshot {
        for _ in 0..20 {
            let s = self.next();
            if f(&s) {
                return s;
            }
        }
        panic!("the windows never showed the expected state");
    }

    /// The computer stays awake while `ms` pass: the clock moves in 30 s steps, each one
    /// reconciled, as the 1 Hz ticks would.
    pub fn awake_for(&self, ms: i64) -> Snapshot {
        let end = self.clock.0.load(Ordering::SeqCst) + ms;
        loop {
            let now = self.clock.0.load(Ordering::SeqCst);
            let step = (end - now).min(30_000);
            self.clock.advance(step);
            self.timer.reconcile();
            let target = now + step;
            let s = self.until(|s| s.now_ms >= target);
            if target >= end {
                return s;
            }
        }
    }

    /// Wires the windows' state to this timer.
    pub fn attach(&self, app: &mut App) {
        app.shell
            .attach(self.timer.clone(), self.windows.clone(), self.prefs.clone());
    }

    pub fn stop(mut self) {
        self.timer.quit();
        drop(self.timer.clone());
        if let Some(s) = self.service.take() {
            drop(self.timer);
            s.join();
        }
    }
}
