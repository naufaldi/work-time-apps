//! A test-only launch of the whole app: the real composition ([`crate::launch::assemble`]),
//! the shell's real timer service on a temp data folder, a test-driven clock, a recorded
//! notification centre and no keychain, browser or network. Synthetic data only.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use rune::memo::MemoVerifyMode;
use rune::{Env, Runtime};
use rune_notify::Permission;
use work_time_core::notify::AlertMessage;
use work_time_core::profile;
use work_time_quota::Tools;
use wt_shell::TimerHandle;

use crate::account::auth::{AuthConfig, MemoryStore};
use crate::app::SIZE;
use crate::calendar::Calendar;
use crate::launch::{Launch, Launched, assemble};
use crate::limits::Limits;
use crate::notifications::{Notifications, Os};
use crate::updates::Updates;
use crate::wiring::AppState;

/// 2026-12-15 09:00 UTC.
pub const T0: i64 = 1_797_238_800_000;
pub const MIN: i64 = 60_000;

/// A notification centre that allows Work Time and keeps every post.
#[derive(Default)]
pub struct Centre {
    pub posted: Mutex<Vec<(String, String)>>,
    /// The person turned Work Time's notifications off in the system's settings.
    pub blocked: AtomicBool,
}

impl Os for Centre {
    fn permission(&self, _: bool) -> Option<Permission> {
        Some(if self.blocked.load(Ordering::SeqCst) {
            Permission::Denied
        } else {
            Permission::Allowed
        })
    }
    fn post(&self, id: &str, message: &AlertMessage) -> bool {
        self.posted
            .lock()
            .unwrap()
            .push((id.to_string(), message.title.to_string()));
        true
    }
    fn open_settings(&self) -> Result<(), String> {
        Ok(())
    }
}

impl Centre {
    pub fn titles(&self) -> Vec<String> {
        self.posted
            .lock()
            .unwrap()
            .iter()
            .map(|(_, t)| t.clone())
            .collect()
    }
}

/// One running app over a data folder.
pub struct Rig {
    pub rt: Runtime<AppState>,
    pub clock: Arc<AtomicI64>,
    pub centre: Arc<Centre>,
    pub base: PathBuf,
    launched: Option<Launched>,
}

impl Rig {
    /// Launches the app on `base` at `now` and waits for the profile to open.
    pub fn launch(base: &Path, now: i64) -> Rig {
        Self::launch_at(base, now, SIZE)
    }

    pub fn launch_at(base: &Path, now: i64, size: (f32, f32)) -> Rig {
        Self::launch_with(base, now, size, Updates::local(base))
    }

    pub fn launch_with(base: &Path, now: i64, size: (f32, f32), updates: Updates) -> Rig {
        let clock = Arc::new(AtomicI64::new(now));
        let centre = Arc::new(Centre::default());
        let read = clock.clone();
        let downloads = base.join("Downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let clock_now: wt_shell::timer::Clock = Arc::new(move || read.load(Ordering::SeqCst));
        let (app, launched) = assemble(Launch {
            data_dir: base.to_path_buf(),
            clock: clock_now.clone(),
            limits: Limits::new(
                base,
                clock_now,
                Tools::within(vec![base.join("tools")]),
                "/Applications/Work Time.app/Contents/MacOS/work-time".into(),
            ),
            updates,
            notifications: Notifications::new(base, centre.clone(), "linux"),
            calendar: Calendar::from_env(),
            auth: AuthConfig::parse(None, None, None),
            tokens: Box::new(MemoryStore::default()),
            sync: Ok(None),
            downloads: Box::new(move || Some(downloads.clone())),
        })
        .expect("the app assembles");
        let mut rt = app.headless_runtime(size, Env::new(false, 1.0));
        rt.verify_memos(MemoVerifyMode::STRICT);
        // Headless Rune reports room for macOS window buttons; Windows and Linux windows never do.
        rt.set_titlebar_inset(0.0);
        rt.step_headless(0.0);
        let mut rig = Rig {
            rt,
            clock,
            centre,
            base: base.to_path_buf(),
            launched: Some(launched),
        };
        rig.sync();
        rig
    }

    pub fn timer(&self) -> TimerHandle {
        self.launched.as_ref().unwrap().running.timer()
    }

    pub fn accounts(&self) -> crate::account::Accounts {
        self.launched.as_ref().unwrap().accounts.clone()
    }

    /// Waits until the timer has handled everything asked of it so far, then lets the window
    /// take in what it published and answered.
    pub fn sync(&mut self) {
        for _ in 0..3 {
            let _ = self.timer().read_wait(|_, _| ());
            self.settle();
        }
    }

    pub fn settle(&mut self) {
        for _ in 0..12 {
            self.rt.step_headless(1.0 / 60.0);
        }
    }

    /// Moves the clock in steps under the gap threshold, reconciling at each, as the 1 Hz
    /// tick would while awake.
    pub fn advance(&mut self, ms: i64) {
        let mut left = ms;
        while left > 0 {
            let step = left.min(30_000);
            self.clock.fetch_add(step, Ordering::SeqCst);
            self.timer().reconcile();
            let _ = self.timer().read_wait(|_, _| ());
            left -= step;
        }
        self.sync();
    }

    /// Moves the clock in one jump with no tick between, as a computer asleep would.
    pub fn sleep(&mut self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
        self.timer().reconcile();
        self.sync();
    }

    /// The window apart from what drives the timer, for tests that hold both.
    pub fn split(mut self) -> (Runtime<AppState>, Driver) {
        let launched = self.launched.take();
        let clock = self.clock.clone();
        let rt = std::mem::replace(
            &mut self.rt,
            rune::App::new(crate::app::spec()).headless_runtime((1.0, 1.0), Env::new(false, 1.0)),
        );
        (rt, Driver { clock, launched })
    }

    /// Quits as the app does after `run` returns: the quit step, then the timer.
    pub fn quit(mut self) {
        if let Some(l) = self.launched.take() {
            l.finish();
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(l) = self.launched.take() {
            l.finish();
        }
    }
}

/// A fresh, empty folder for one test's data.
pub fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "work-time-root-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn local(base: &Path) -> PathBuf {
    profile::local_profile(base)
}

/// A browser whose person has already agreed: the redirect back to the app's loopback listener
/// is sent before this returns, so the app's first look finds it instead of a later poll.
pub fn consent_at_once(url: &str) {
    let page = ureq::AgentBuilder::new()
        .redirects(0)
        .build()
        .get(url)
        .call()
        .expect("the consent page answers");
    let back = url::Url::parse(page.header("location").expect("a redirect to the app")).unwrap();
    let mut app = TcpStream::connect(("127.0.0.1", back.port().unwrap())).unwrap();
    write!(
        app,
        "GET {}?{} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        back.path(),
        back.query().unwrap()
    )
    .unwrap();
    std::thread::spawn(move || app.read_to_end(&mut Vec::new()));
}

/// The timer side of a split [`Rig`]: its clock and its ticks.
pub struct Driver {
    pub clock: Arc<AtomicI64>,
    launched: Option<Launched>,
}

impl Driver {
    pub fn timer(&self) -> TimerHandle {
        self.launched.as_ref().unwrap().running.timer()
    }
    /// A tick now, as the 1 Hz tick or a wake would.
    pub fn tick(&self) {
        self.timer().reconcile();
    }
    /// Waits until the timer has handled everything asked of it so far.
    pub fn flush(&self) {
        let _ = self.timer().read_wait(|_, _| ());
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        if let Some(l) = self.launched.take() {
            l.finish();
        }
    }
}
