//! What reaches the operating system, through the shell's real timer funnel and a real engine
//! on a throwaway profile, with a recorder standing in for the OS. Expected words and outcomes
//! come from product rules D8 (on by default, per computer), "each alert once, quiet follow-up
//! once", and "turning notifications back on never replays an old alert" (SESS-51 checks).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune_notify::Permission;
use work_time_core::model::Alert;
use work_time_core::notify::{AlertMessage, NotifyPrefs, NotifyView, OsPermission};
use work_time_core::profile;
use work_time_core::water::WaterSettings;
use wt_shell::desktop::Desktop;
use wt_shell::timer::{Published, Timer, TimerService};

use super::copy::{self, Action, Tone};
use super::live::{Notifications, TEST_ID};
use super::os::{Os, confirmed_post, read_status};

pub(super) const MIN: i64 = 60_000;
/// 2026-12-17 09:00 UTC.
pub(super) const T0: i64 = 1_797_498_000_000;

/// One notification as the system received it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Posted {
    pub id: String,
    pub title: String,
    pub body: String,
    pub silent: bool,
}

/// Stands in for the operating system: answers with `answer`, takes posts while `accept`.
pub(super) struct FakeOs {
    pub answer: Mutex<Option<Permission>>,
    pub accept: AtomicBool,
    pub posted: Mutex<Vec<Posted>>,
    pub attempts: AtomicUsize,
    pub asked: AtomicUsize,
    pub settings_opened: AtomicUsize,
    /// Do not disturb: posts are taken, but show no banner and make no sound.
    pub dnd: AtomicBool,
    /// Held by a test to keep the system from answering yet.
    pub answering: Mutex<()>,
    /// How often the system has said whether Work Time may post.
    pub answered: AtomicUsize,
    /// Held by a test to stall a read after the permission answer.
    pub dnd_answering: Mutex<()>,
}

impl FakeOs {
    pub fn allowing() -> Arc<FakeOs> {
        Arc::new(FakeOs {
            answer: Mutex::new(Some(Permission::Allowed)),
            accept: AtomicBool::new(true),
            posted: Mutex::new(Vec::new()),
            attempts: AtomicUsize::new(0),
            asked: AtomicUsize::new(0),
            settings_opened: AtomicUsize::new(0),
            dnd: AtomicBool::new(false),
            answering: Mutex::new(()),
            answered: AtomicUsize::new(0),
            dnd_answering: Mutex::new(()),
        })
    }

    pub fn blocking(answer: Permission) -> Arc<FakeOs> {
        let os = Self::allowing();
        *os.answer.lock().unwrap() = Some(answer);
        os.accept.store(false, Ordering::SeqCst);
        os
    }

    pub fn titles(&self) -> Vec<String> {
        self.posted
            .lock()
            .unwrap()
            .iter()
            .map(|p| p.title.clone())
            .collect()
    }

    pub fn posted(&self) -> Vec<Posted> {
        self.posted.lock().unwrap().clone()
    }
}

impl Os for FakeOs {
    fn permission(&self, ask: bool) -> Option<Permission> {
        let _answering = self.answering.lock().unwrap();
        if ask {
            self.asked.fetch_add(1, Ordering::SeqCst);
        }
        let answer = *self.answer.lock().unwrap();
        self.answered.fetch_add(1, Ordering::SeqCst);
        answer
    }
    fn post(&self, id: &str, m: &AlertMessage) -> bool {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        if !self.accept.load(Ordering::SeqCst) {
            return false;
        }
        self.posted.lock().unwrap().push(Posted {
            id: id.to_string(),
            title: m.title.to_string(),
            body: m.body.clone(),
            silent: m.silent,
        });
        true
    }
    fn open_settings(&self) -> Result<(), String> {
        self.settings_opened.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn do_not_disturb(&self) -> bool {
        let _answering = self.dnd_answering.lock().unwrap();
        self.dnd.load(Ordering::SeqCst)
    }
}

pub(super) mod tempdir {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub struct Dir(pub PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    pub fn new(name: &str) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "wt-notify-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

struct NoWindows;
impl Desktop for NoWindows {
    fn show_main(&self) {}
    fn open_mini(&self) {}
    fn set_mini_on_top(&self, _: bool) {}
    fn request_quit(&self) {}
    fn ask_quit(&self) {}
    fn quit_now(&self) {}
}

/// Waits for the service's worker to finish its action, as the window's poll would.
pub(super) fn idle(n: &Notifications) {
    let end = Instant::now() + Duration::from_secs(10);
    while !n.is_idle() {
        assert!(
            Instant::now() < end,
            "the notifications worker never finished"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The shell's timer over a real engine on `dir`'s local profile, delivering to `n`.
struct Rig {
    timer: Timer,
    clock: Arc<AtomicI64>,
}

impl Rig {
    fn open(dir: &Path, n: &Notifications, now: i64) -> (Rig, Vec<Alert>) {
        let clock = Arc::new(AtomicI64::new(now));
        let c = clock.clone();
        let (engine, launch) = profile::open_profile(&profile::local_profile(dir), now).unwrap();
        let timer = Timer::new(
            engine,
            Arc::new(move || c.load(Ordering::SeqCst)),
            Box::new(n.sink()),
            Box::new(|_: Published| {}),
            Arc::new(NoWindows),
        );
        (Rig { timer, clock }, launch)
    }

    fn start(dir: &Path, n: &Notifications) -> Rig {
        let (mut rig, launch) = Self::open(dir, n, T0);
        rig.timer.deliver(&launch);
        rig
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    /// The 1 Hz ticks for `ms`, in 10 s steps.
    fn run(&mut self, ms: i64) {
        let end = self.now() + ms;
        while self.now() < end {
            self.clock
                .fetch_add(10_000.min(end - self.now()), Ordering::SeqCst);
            self.timer.tick().unwrap();
        }
    }

    fn start_focus(&mut self) {
        self.timer.apply(|e, now| e.start_focus(now, None)).unwrap();
    }

    fn start_break(&mut self) {
        self.timer.apply(|e, now| e.start_break(now)).unwrap();
    }

    fn water(&mut self, s: WaterSettings) {
        self.timer
            .apply(move |e, now| e.water_settings(now, s).map(|_| Vec::new()))
            .unwrap();
    }
}

/// What the profile's database recorded for each alert, read fresh from disk, in claim order.
fn recorded(dir: &Path) -> Vec<(String, String)> {
    let db = profile::local_profile(dir).join("work-time.db");
    let conn = rusqlite::Connection::open(db).unwrap();
    let mut q = conn
        .prepare("SELECT key, result FROM notifications ORDER BY attempted_at, rowid")
        .unwrap();
    q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn results(dir: &Path) -> Vec<String> {
    recorded(dir).into_iter().map(|(_, r)| r).collect()
}

fn service(dir: &Path, os: Arc<FakeOs>) -> Notifications {
    let n = Notifications::new(dir, os, "other");
    n.refresh();
    idle(&n);
    n
}

fn data(name: &str) -> (tempdir::Dir, PathBuf) {
    let d = tempdir::new(name);
    let p = d.0.clone();
    (d, p)
}

#[test]
fn every_alert_reaches_the_system_once_and_the_follow_up_is_quiet() {
    let (_d, dir) = data("once");
    let os = FakeOs::allowing();
    let n = service(&dir, os.clone());
    let mut rig = Rig::start(&dir, &n);

    rig.start_focus();
    assert_eq!(os.titles(), ["Focus started"]);

    rig.run(5 * MIN);
    rig.timer.apply(|e, now| e.pause(now)).unwrap();
    rig.run(2 * MIN);
    rig.timer.apply(|e, now| e.resume(now)).unwrap();
    assert_eq!(
        os.titles(),
        ["Focus started"],
        "pausing and resuming is not a new start"
    );

    rig.run(20 * MIN);
    rig.run(5 * MIN);
    rig.run(20 * MIN);
    let posted = os.posted();
    let titles: Vec<&str> = posted.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Focus started", "Focus done", "Still outside the cycle"],
        "focus done once, then one quiet reminder at +5, never repeated"
    );
    assert_eq!(
        posted[1].body,
        "+1 Pomodoro. Start break when you're ready."
    );
    assert!(
        !posted[0].silent && !posted[1].silent,
        "focus alerts make a sound"
    );
    assert!(posted[2].silent, "the +5 follow-up is quiet");
    let ids: std::collections::HashSet<&str> = posted.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids.len(),
        3,
        "each alert posts under its own id, none replaces another"
    );

    rig.start_break();
    rig.run(5 * MIN);
    rig.run(10 * MIN);
    let titles = os.titles();
    assert_eq!(
        titles.len(),
        5,
        "break start and break over, once each: {titles:?}"
    );
    assert!(titles[3].starts_with("Break started"));
    assert_eq!(titles[4], "Break over");
    assert!(
        os.posted()[3..].iter().all(|p| !p.silent),
        "break alerts make a sound"
    );
    assert_eq!(
        results(&dir),
        ["sent"; 5],
        "each recorded sent in the profile"
    );
}

#[test]
fn water_alerts_follow_the_water_settings() {
    let (_d, dir) = data("water");
    let os = FakeOs::allowing();
    let n = service(&dir, os.clone());
    let mut rig = Rig::start(&dir, &n);

    rig.water(WaterSettings {
        enabled: false,
        ..WaterSettings::default()
    });
    rig.start_focus();
    rig.run(25 * MIN);
    rig.start_break();
    assert_eq!(
        os.titles().last().map(String::as_str),
        Some("Break started"),
        "break reminders off: the break start carries no water"
    );
    rig.run(5 * MIN);

    rig.water(WaterSettings {
        enabled: true,
        timed_min: Some(30),
        ..WaterSettings::default()
    });
    let before = os.titles().len();
    rig.run(95 * MIN);
    let water: Vec<Posted> = os.posted()[before..]
        .iter()
        .filter(|p| p.title == "Time for water")
        .cloned()
        .collect();
    assert_eq!(water.len(), 1, "one timed reminder until it's answered");
    assert_eq!(
        water[0].body,
        "Have a drink, then log it or skip it in Work Time."
    );
}

#[test]
fn off_sends_nothing_and_turning_back_on_never_replays() {
    let (_d, dir) = data("off");
    let os = FakeOs::allowing();
    let n = service(&dir, os.clone());
    let mut rig = Rig::start(&dir, &n);

    n.set_enabled(false);
    idle(&n);
    assert!(
        !NotifyPrefs::load(&dir).enabled(),
        "off is saved on this computer and read back fresh"
    );
    rig.start_focus();
    rig.run(25 * MIN);
    rig.run(6 * MIN);
    assert!(
        os.posted().is_empty(),
        "nothing reaches the system while off"
    );
    assert_eq!(os.attempts.load(Ordering::SeqCst), 0);
    assert_eq!(
        results(&dir),
        ["off"; 3],
        "focus start, done and +5 recorded off"
    );

    n.set_enabled(true);
    idle(&n);
    assert!(NotifyPrefs::load(&dir).enabled());
    rig.run(20 * MIN);
    assert!(
        os.posted().is_empty(),
        "focus start, focus done and the +5 reminder claimed while off never arrive later"
    );

    rig.start_break();
    assert_eq!(os.posted().len(), 1, "a new alert after turning on is sent");
    assert!(os.titles()[0].starts_with("Break started"));
    assert_eq!(results(&dir), ["off", "off", "off", "sent"]);
}

#[test]
fn a_blocked_system_is_shown_and_its_refused_alerts_are_not_retried() {
    let (_d, dir) = data("denied");
    let os = FakeOs::blocking(Permission::Denied);
    let n = service(&dir, os.clone());
    let p = n.panel().unwrap();
    assert_eq!(p.view.permission, OsPermission::Denied);
    let s = copy::status(&p.view);
    assert_eq!(s.tone, Tone::Warn);
    assert_eq!(
        s.line,
        "This system's notification service refused Work Time. The tray badge, the dial and the cards in the app still show each moment."
    );
    assert!(s.actions.is_empty(), "Linux has no settings page to open");

    let mut rig = Rig::start(&dir, &n);
    rig.start_focus();
    rig.run(25 * MIN);
    rig.run(30 * MIN);
    assert_eq!(
        os.attempts.load(Ordering::SeqCst),
        3,
        "focus start, done and the reminder are each tried once, never again"
    );
    assert_eq!(
        results(&dir),
        ["failed"; 3],
        "a refused alert is recorded failed, never sent"
    );

    os.accept.store(true, Ordering::SeqCst);
    *os.answer.lock().unwrap() = Some(Permission::Allowed);
    rig.run(10 * MIN);
    assert!(
        os.posted().is_empty(),
        "allowing later doesn't replay refused alerts"
    );
}

#[test]
fn launch_alerts_reach_the_system_once() {
    let (_d, dir) = data("launch");
    let os = FakeOs::allowing();
    let n = service(&dir, os.clone());
    {
        let mut rig = Rig::start(&dir, &n);
        rig.start_focus();
        rig.run(24 * MIN + 50_000);
    }
    os.posted.lock().unwrap().clear();

    // Quit 10 s before the focus ends, start again 20 s later: under the one-minute gap, so
    // the focus simply ended while the app was closed.
    let (rig, launch) = Rig::open(&dir, &n, T0 + 25 * MIN + 20_000);
    let clock = rig.clock.clone();
    let (service, handle) = TimerService::start(rig.timer, launch);
    handle.reconcile();
    clock.fetch_add(MIN, Ordering::SeqCst);
    handle.reconcile();
    let _ = handle.apply_wait(|_, _| Ok(Vec::new()));
    handle.quit();
    service.join();
    assert_eq!(
        os.titles(),
        ["Focus done"],
        "the focus that ended while closed is announced once at launch"
    );
}

#[test]
fn send_a_test_uses_the_real_path_and_needs_notifications_on() {
    let (_d, dir) = data("test");
    let os = FakeOs::allowing();
    let n = service(&dir, os.clone());

    n.send_test();
    idle(&n);
    let posted = os.posted();
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0].id, TEST_ID);
    assert_eq!(posted[0].title, "Notifications are on");
    assert_eq!(
        posted[0].body,
        "Work Time will alert you here for focus, breaks and water."
    );
    assert_eq!(
        n.panel().unwrap().notice.map(|x| x.words).as_deref(),
        Some("Test sent. If nothing appeared, check notification settings.")
    );

    n.set_enabled(false);
    idle(&n);
    n.send_test();
    idle(&n);
    assert_eq!(os.posted().len(), 1, "no test while off");
    assert_eq!(
        n.panel().unwrap().notice.map(|x| x.words).as_deref(),
        Some("Turn notifications on first.")
    );

    let refused = FakeOs::blocking(Permission::Denied);
    let (_d2, dir2) = data("test-refused");
    let n2 = service(&dir2, refused);
    n2.send_test();
    idle(&n2);
    let notice = n2.panel().unwrap().notice.unwrap();
    assert!(notice.warn);
    assert_eq!(
        notice.words,
        "The test didn't send. Check notification settings."
    );
}

#[test]
fn turning_on_asks_on_macos_and_off_only_saves() {
    let (_d, dir) = data("ask");
    let os = FakeOs::allowing();
    *os.answer.lock().unwrap() = Some(Permission::NotDetermined);
    let n = Notifications::new(&dir, os.clone(), "macos");
    n.refresh();
    idle(&n);
    let p = n.panel().unwrap();
    assert!(p.view.can_request);
    assert_eq!(copy::status(&p.view).actions, [Action::Request]);

    n.set_enabled(false);
    idle(&n);
    assert_eq!(
        os.asked.load(Ordering::SeqCst),
        0,
        "turning off never prompts"
    );
    n.set_enabled(true);
    idle(&n);
    assert_eq!(os.asked.load(Ordering::SeqCst), 1, "turning on is asking");
    n.request();
    idle(&n);
    assert_eq!(os.asked.load(Ordering::SeqCst), 2);
}

fn view(platform: &'static str, enabled: bool, answer: Option<Permission>) -> NotifyView {
    let (permission, detail) = read_status(platform, answer);
    NotifyView {
        enabled,
        platform,
        permission,
        can_request: platform == "macos" && permission == OsPermission::NotDetermined,
        can_open_settings: platform != "other",
        do_not_disturb: false,
        detail,
    }
}

#[test]
fn each_platform_says_only_what_its_system_answered() {
    let fallback = "The tray badge, the dial and the cards in the app still show each moment.";
    type Case = (
        &'static str,
        bool,
        Option<Permission>,
        Tone,
        String,
        Vec<Action>,
    );
    let cases: Vec<Case> = vec![
        ("macos", true, Some(Permission::Allowed), Tone::Ok, "macOS allows Work Time's notifications.".into(), vec![Action::Test]),
        ("macos", true, Some(Permission::Provisional), Tone::Ok, "macOS allows Work Time's notifications.".into(), vec![Action::Test]),
        ("macos", true, Some(Permission::NotDetermined), Tone::Warn, "macOS hasn't been asked yet. Allow notifications to see them.".into(), vec![Action::Request]),
        ("macos", true, Some(Permission::Denied), Tone::Warn, format!("Notifications for Work Time are off in System Settings. {fallback}"), vec![Action::Settings]),
        ("macos", true, Some(Permission::Unavailable), Tone::Quiet, "This development build has no app identity, so macOS can't report or ask for notification access. Install Work Time to check it.".into(), vec![Action::Test, Action::Settings]),
        ("macos", true, None, Tone::Quiet, "macOS didn't answer. Try again in a moment.".into(), vec![Action::Test, Action::Settings]),
        ("windows", true, Some(Permission::Allowed), Tone::Ok, "Windows allows Work Time's notifications.".into(), vec![Action::Test]),
        ("windows", true, Some(Permission::Denied), Tone::Warn, format!("Windows turned notifications off for Work Time. {fallback}"), vec![Action::Settings]),
        ("windows", true, Some(Permission::Unavailable), Tone::Quiet, "Windows couldn't report the notification setting for this build.".into(), vec![Action::Test, Action::Settings]),
        ("other", true, Some(Permission::Allowed), Tone::Ok, "This system allows Work Time's notifications.".into(), vec![Action::Test]),
        ("other", true, Some(Permission::Denied), Tone::Warn, format!("This system's notification service refused Work Time. {fallback}"), vec![]),
        ("other", true, Some(Permission::Unavailable), Tone::Quiet, "No notification service is running on this system, so desktop alerts can't show.".into(), vec![Action::Test]),
        ("other", true, None, Tone::Quiet, "This system's notification service didn't answer. Try again in a moment.".into(), vec![Action::Test]),
        ("windows", false, Some(Permission::Allowed), Tone::Quiet, format!("Off. {fallback}"), vec![]),
        ("macos", false, Some(Permission::Denied), Tone::Quiet, format!("Off. {fallback}"), vec![]),
    ];
    for (platform, enabled, answer, tone, line, actions) in cases {
        let s = copy::status(&view(platform, enabled, answer));
        assert_eq!(
            (s.tone, s.line.as_str(), s.actions.as_slice()),
            (tone, line.as_str(), actions.as_slice()),
            "{platform} enabled={enabled} answer={answer:?}"
        );
    }
    for platform in ["macos", "windows", "other"] {
        assert_ne!(
            read_status(platform, None).0,
            OsPermission::Granted,
            "no answer is never shown as allowed"
        );
        assert_ne!(
            read_status(platform, Some(Permission::Unavailable)).0,
            OsPermission::Granted
        );
    }
}

/// The OS as `RuneOs` drives it: `confirmed_post` over a stand-in system whose permission,
/// queue admission and server acceptance are set separately.
struct PlatformOs {
    platform: &'static str,
    answer: Mutex<Option<Permission>>,
    queued: AtomicBool,
    server_takes: AtomicBool,
    asked: AtomicUsize,
    shown: Mutex<Vec<String>>,
}

impl PlatformOs {
    fn new(platform: &'static str, answer: Permission) -> Arc<PlatformOs> {
        Arc::new(PlatformOs {
            platform,
            answer: Mutex::new(Some(answer)),
            queued: AtomicBool::new(true),
            server_takes: AtomicBool::new(true),
            asked: AtomicUsize::new(0),
            shown: Mutex::new(Vec::new()),
        })
    }
}

impl Os for PlatformOs {
    fn permission(&self, ask: bool) -> Option<Permission> {
        if ask {
            self.asked.fetch_add(1, Ordering::SeqCst);
        }
        *self.answer.lock().unwrap()
    }
    fn post(&self, _: &str, m: &AlertMessage) -> bool {
        let ok = confirmed_post(
            self.platform,
            || *self.answer.lock().unwrap(),
            || {
                self.asked.fetch_add(1, Ordering::SeqCst);
            },
            || self.queued.load(Ordering::SeqCst),
            || self.server_takes.load(Ordering::SeqCst),
        );
        if ok {
            self.shown.lock().unwrap().push(m.title.to_string());
        }
        ok
    }
    fn open_settings(&self) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn macos_first_focus_asks_and_reports_the_unanswered_alert_as_not_sent() {
    let (_d, dir) = data("mac-first");
    let os = PlatformOs::new("macos", Permission::NotDetermined);
    let n = Notifications::new(&dir, os.clone(), "macos");
    let mut rig = Rig::start(&dir, &n);

    rig.start_focus();
    assert_eq!(
        os.asked.load(Ordering::SeqCst),
        1,
        "the first alert shows the prompt"
    );
    assert!(os.shown.lock().unwrap().is_empty());
    assert_eq!(
        results(&dir),
        ["failed"],
        "an alert posted before the answer isn't called sent"
    );

    *os.answer.lock().unwrap() = Some(Permission::Denied);
    rig.run(25 * MIN);
    assert_eq!(
        results(&dir),
        ["failed", "failed"],
        "denied: focus done is not sent either"
    );

    *os.answer.lock().unwrap() = Some(Permission::Allowed);
    rig.run(10 * MIN);
    assert_eq!(
        os.shown.lock().unwrap().as_slice(),
        ["Still outside the cycle"],
        "allowed later: only the next new alert arrives, nothing is replayed"
    );
    assert_eq!(results(&dir), ["failed", "failed", "sent"]);
}

#[test]
fn a_linux_server_refusing_the_post_itself_is_recorded_failed() {
    let (_d, dir) = data("linux-post-denied");
    let os = PlatformOs::new("other", Permission::Allowed);
    os.server_takes.store(false, Ordering::SeqCst);
    let n = Notifications::new(&dir, os.clone(), "other");
    let mut rig = Rig::start(&dir, &n);

    rig.start_focus();
    assert_eq!(
        results(&dir),
        ["failed"],
        "queued but refused by the server is not sent"
    );
    os.server_takes.store(true, Ordering::SeqCst);
    rig.run(25 * MIN);
    assert_eq!(
        results(&dir),
        ["failed", "sent"],
        "no replay; the next alert is sent"
    );
}

#[test]
fn a_post_counts_as_sent_only_when_the_system_took_it() {
    use std::cell::Cell;
    for (platform, answer, queued, taken, sent, posts, asks) in [
        ("macos", Some(Permission::Allowed), true, true, true, 1, 0),
        (
            "macos",
            Some(Permission::Provisional),
            true,
            true,
            true,
            1,
            0,
        ),
        (
            "macos",
            Some(Permission::NotDetermined),
            true,
            true,
            false,
            0,
            1,
        ),
        ("macos", Some(Permission::Denied), true, true, false, 0, 0),
        (
            "macos",
            Some(Permission::Unavailable),
            true,
            true,
            false,
            0,
            0,
        ),
        ("macos", None, true, true, false, 0, 0),
        ("windows", Some(Permission::Allowed), true, true, true, 1, 0),
        (
            "windows",
            Some(Permission::Denied),
            false,
            false,
            false,
            1,
            0,
        ),
        ("other", Some(Permission::Allowed), true, true, true, 1, 0),
        ("other", Some(Permission::Allowed), true, false, false, 1, 0),
        ("other", Some(Permission::Allowed), false, true, false, 1, 0),
        ("other", Some(Permission::Denied), true, true, false, 0, 0),
        (
            "other",
            Some(Permission::Unavailable),
            true,
            true,
            false,
            0,
            0,
        ),
        ("other", None, true, true, false, 0, 0),
    ] {
        let (posted, asked) = (Cell::new(0), Cell::new(0));
        let got = confirmed_post(
            platform,
            || answer,
            || asked.set(asked.get() + 1),
            || {
                posted.set(posted.get() + 1);
                queued
            },
            || taken,
        );
        assert_eq!(
            (got, posted.get(), asked.get()),
            (sent, posts, asks),
            "{platform} {answer:?} queued={queued} taken={taken}"
        );
    }
}
