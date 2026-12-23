//! The one running notifications service: the per-computer switch, what the operating system
//! last said, and the panel's actions. Reads and prompts run on worker threads (macOS waits on
//! its prompt; Linux on the session bus), never on the UI thread. Every change bumps a revision
//! and wakes the window, which reads [`Notifications::panel`] again.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use rune::Waker;
use work_time_core::notify::{self, NotifyPrefs, NotifyView, OsPermission, PLATFORM};

use super::copy;
use super::os::{Os, RuneOs, read_status};
use super::sink::NotifySink;

/// The id the test notification posts under: a new test replaces the last one.
pub const TEST_ID: &str = "work-time-test";

/// A short result of the last action, shown in the panel until the next one or until it closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub words: String,
    pub warn: bool,
}

/// What the panel draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    pub view: NotifyView,
    /// An action is running; the switch and buttons wait for it.
    pub busy: bool,
    pub notice: Option<Notice>,
}

#[derive(Default)]
struct Shared {
    /// `None` until the system first answers.
    os: Option<(OsPermission, Option<String>)>,
    do_not_disturb: bool,
    /// Reads still waiting on the system.
    reading: usize,
    /// Tickets handed to reads of the system, in the order they asked.
    asked: u64,
    /// The ticket of the answer shown; one asked for earlier never replaces it.
    shown: u64,
    busy: bool,
    notice: Option<Notice>,
    revision: u64,
}

impl Shared {
    fn answer(&mut self, ticket: u64, os: (OsPermission, Option<String>), do_not_disturb: bool) {
        if ticket > self.shown {
            self.shown = ticket;
            self.os = Some(os);
            self.do_not_disturb = do_not_disturb;
        }
    }
}

struct Inner {
    prefs: NotifyPrefs,
    os: Arc<dyn Os>,
    platform: &'static str,
    shared: Mutex<Shared>,
    waker: Mutex<Option<Waker>>,
}

/// Cheap to clone; every clone is the same service.
#[derive(Clone)]
pub struct Notifications(Arc<Inner>);

impl std::fmt::Debug for Notifications {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Notifications")
            .field("enabled", &self.enabled())
            .field("revision", &self.revision())
            .finish()
    }
}

impl Notifications {
    /// The real operating system, with the switch saved in `<data_dir>/notifications.json`
    /// (the shell's `lifecycle::data_dir()`).
    pub fn local(data_dir: &Path) -> Self {
        Self::new(data_dir, Arc::new(RuneOs), PLATFORM)
    }

    /// Any [`Os`], read as `platform` would be (`macos`, `windows` or `other`).
    pub fn new(data_dir: &Path, os: Arc<dyn Os>, platform: &'static str) -> Self {
        Notifications(Arc::new(Inner {
            prefs: NotifyPrefs::load(data_dir),
            os,
            platform,
            shared: Mutex::new(Shared::default()),
            waker: Mutex::new(None),
        }))
    }

    /// The shell's alert sink over this service: `ShellConfig::local(dir, Box::new(n.sink()))`.
    pub fn sink(&self) -> NotifySink {
        NotifySink::new(self.clone())
    }

    pub fn set_waker(&self, waker: Waker) {
        *self.0.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    pub fn enabled(&self) -> bool {
        self.0.prefs.enabled()
    }

    pub(super) fn os(&self) -> &dyn Os {
        self.0.os.as_ref()
    }

    pub fn revision(&self) -> u64 {
        self.shared().revision
    }

    fn shared(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.0.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The panel's state, or `None` until the system first answers.
    pub fn panel(&self) -> Option<Panel> {
        let s = self.shared();
        let (permission, detail) = s.os.clone()?;
        let mut view = notify::view(self.enabled(), permission, detail);
        view.platform = self.0.platform;
        view.can_request = self.0.platform == "macos" && permission == OsPermission::NotDetermined;
        view.can_open_settings = self.0.platform != "other";
        view.do_not_disturb = s.do_not_disturb;
        Some(Panel {
            view,
            busy: s.busy,
            notice: s.notice.clone(),
        })
    }

    fn changed(&self, f: impl FnOnce(&mut Shared)) {
        {
            let mut s = self.shared();
            f(&mut s);
            s.revision += 1;
        }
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

    /// Taken just before asking the system, so answers rank by when they were true.
    fn ticket(&self) -> u64 {
        let mut s = self.shared();
        s.asked += 1;
        s.asked
    }

    fn read(&self, ask: bool) -> (OsPermission, Option<String>) {
        read_status(self.0.platform, self.0.os.permission(ask))
    }

    /// Runs `work` on a worker thread unless another action runs, then reads the system again
    /// (asking when `work` returns true) and records its notice. False when busy.
    fn act(&self, work: impl FnOnce(&Self) -> (bool, Option<Notice>) + Send + 'static) -> bool {
        {
            let mut s = self.shared();
            if s.busy {
                return false;
            }
            s.busy = true;
        }
        self.changed(|s| s.notice = None);
        let me = self.clone();
        let started = std::thread::Builder::new()
            .name("notifications".into())
            .spawn(move || {
                let (ask, notice) = work(&me);
                // The prompt's answer is as new as the moment the person gave it.
                let prompted = ask.then(|| me.read(true));
                let ticket = me.ticket();
                let os = prompted.unwrap_or_else(|| me.read(false));
                let do_not_disturb = me.0.os.do_not_disturb();
                me.changed(|s| {
                    s.answer(ticket, os, do_not_disturb);
                    s.busy = false;
                    s.notice = notice;
                });
            });
        if let Err(e) = started {
            self.changed(|s| {
                s.busy = false;
                s.notice = Some(Notice {
                    words: format!("Couldn't check notifications: {e}"),
                    warn: true,
                });
            });
            return false;
        }
        true
    }

    /// Reads what the system allows now (on launch, when the panel opens, when the window gets
    /// focus back from System Settings). Nobody asked for it, so the switch and buttons keep
    /// working and the last action's result stays.
    pub fn refresh(&self) {
        self.shared().reading += 1;
        let ticket = self.ticket();
        let me = self.clone();
        let started = std::thread::Builder::new()
            .name("notifications".into())
            .spawn(move || {
                let os = me.read(false);
                let do_not_disturb = me.0.os.do_not_disturb();
                me.changed(|s| {
                    s.reading -= 1;
                    s.answer(ticket, os, do_not_disturb);
                });
            });
        if let Err(e) = started {
            self.changed(|s| {
                s.reading -= 1;
                s.notice.get_or_insert(Notice {
                    words: format!("Couldn't check notifications: {e}"),
                    warn: true,
                });
            });
        }
    }

    /// The system has answered and nothing is running.
    #[cfg(test)]
    pub(super) fn is_idle(&self) -> bool {
        let s = self.shared();
        s.os.is_some() && !s.busy && s.reading == 0
    }

    /// Saves the switch first. Turning it on is the person asking for alerts, so macOS shows
    /// its prompt then if it hasn't asked yet. Off only saves.
    pub fn set_enabled(&self, on: bool) -> bool {
        self.act(move |me| match me.0.prefs.set_enabled(on) {
            Ok(()) => (on, None),
            Err(e) => (
                false,
                Some(Notice {
                    words: e.to_string(),
                    warn: true,
                }),
            ),
        })
    }

    /// "Allow notifications": the macOS prompt, then the state it left.
    pub fn request(&self) -> bool {
        self.act(|_| (true, None))
    }

    pub fn open_settings(&self) -> bool {
        self.act(|me| match me.0.os.open_settings() {
            Ok(()) => (false, None),
            Err(e) => (
                false,
                Some(Notice {
                    words: format!("Couldn't open notification settings: {e}"),
                    warn: true,
                }),
            ),
        })
    }

    /// Sends one test notification through the same path real alerts take.
    pub fn send_test(&self) -> bool {
        self.act(|me| {
            if !me.enabled() {
                return (
                    false,
                    Some(Notice {
                        words: copy::TEST_NEEDS_ON.into(),
                        warn: true,
                    }),
                );
            }
            let notice = if me.0.os.post(TEST_ID, &notify::test_message()) {
                Notice {
                    words: if me.0.os.do_not_disturb() {
                        copy::TEST_SENT_QUIETLY
                    } else {
                        copy::TEST_SENT
                    }
                    .into(),
                    warn: false,
                }
            } else {
                Notice {
                    words: "The test didn't send. Check notification settings.".into(),
                    warn: true,
                }
            };
            (false, Some(notice))
        })
    }

    /// Clears the last action's result (the panel closed).
    pub fn dismiss_notice(&self) {
        if self.shared().notice.is_some() {
            self.changed(|s| s.notice = None);
        }
    }
}
