//! NAU-395: native desktop alerts for focus, breaks and water, driven through the real engine
//! and the delivery boundary (`notify::dispatch`) with a recording notifier in place of the OS.
use std::cell::RefCell;

use work_time_core::engine::Engine;
use work_time_core::model::Alert;
use work_time_core::notify::{dispatch, AlertMessage, Notifier, NotifyPrefs};
use work_time_core::water::{WaterKind, WaterSettings};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

#[derive(Default)]
struct Screen {
    shown: RefCell<Vec<AlertMessage>>,
}

impl Notifier for Screen {
    fn show(&self, message: &AlertMessage) -> Result<(), String> {
        self.shown.borrow_mut().push(message.clone());
        Ok(())
    }
}

impl Screen {
    fn titles(&self) -> Vec<&'static str> {
        self.shown.borrow().iter().map(|m| m.title).collect()
    }
}

/// The app's path: the engine claims alerts, the shell sends them and records each result.
fn deliver(e: &Engine, screen: &Screen, enabled: bool, alerts: Vec<Alert>) {
    for (key, result) in dispatch(&alerts, enabled, screen) {
        e.record_alert_result(&key, result).unwrap();
    }
}

/// Ticks like the 1 Hz scheduler (every 15 s here), delivering what each tick claims.
fn run(e: &mut Engine, screen: &Screen, from: i64, to: i64) {
    let mut t = from + SEC;
    while t <= to {
        let a = e.tick(t).unwrap();
        deliver(e, screen, true, a);
        t += 15 * SEC;
    }
    let a = e.tick(to).unwrap();
    deliver(e, screen, true, a);
}

fn water_off(e: &mut Engine, now: i64) {
    e.water_settings(
        now,
        WaterSettings {
            enabled: false,
            interval_min: 60,
            target: None,
            timed_min: None,
        },
    )
    .unwrap();
}

fn timed(e: &mut Engine, now: i64, every: Option<i64>, at_breaks: bool) {
    e.water_settings(
        now,
        WaterSettings {
            enabled: at_breaks,
            interval_min: 60,
            target: None,
            timed_min: every,
        },
    )
    .unwrap();
}

#[test]
fn a_full_cycle_alerts_focus_start_focus_done_quiet_reminder_break_start_and_break_over_once_each()
{
    let mut e = Engine::open_in_memory(T0).unwrap();
    let screen = Screen::default();
    let task = e.task_create(T0, "Salary review", None).unwrap();

    let a = e.start_focus(T0, Some(task)).unwrap();
    deliver(&e, &screen, true, a);
    assert_eq!(screen.titles(), ["Focus started"]);

    run(&mut e, &screen, T0, T0 + 25 * MIN);
    assert_eq!(
        screen.titles(),
        ["Focus started", "Focus done"],
        "focus end and break due arrive as one alert"
    );

    run(&mut e, &screen, T0 + 25 * MIN, T0 + 45 * MIN);
    assert_eq!(
        screen.titles(),
        ["Focus started", "Focus done", "Still outside the cycle"],
        "one quiet follow-up at +5 and nothing after it"
    );
    assert!(screen.shown.borrow()[2].silent, "the +5 follow-up is quiet");
    let snap = e.snapshot(T0 + 45 * MIN).unwrap();
    assert!(snap.badge, "the badge still carries the missed break");

    let a = e.start_break(T0 + 45 * MIN).unwrap();
    deliver(&e, &screen, true, a);
    assert_eq!(screen.titles().len(), 4);
    assert_eq!(
        screen.titles()[3],
        "Break started · time for water",
        "the break's water card rides on the break alert instead of a second one"
    );
    assert!(e.snapshot(T0 + 45 * MIN).unwrap().water.nudge.is_some());

    run(&mut e, &screen, T0 + 45 * MIN, T0 + 70 * MIN);
    assert_eq!(
        screen.titles(),
        [
            "Focus started",
            "Focus done",
            "Still outside the cycle",
            "Break started · time for water",
            "Break over"
        ]
    );

    for m in screen.shown.borrow().iter() {
        if m.title != "Focus done" {
            assert!(
                !m.body.contains("Salary review"),
                "{} shows no to-do title on a lock screen",
                m.title
            );
        }
    }
}

#[test]
fn focus_started_comes_once_per_new_run_never_on_resume_switch_or_category() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let screen = Screen::default();
    let a1 = e.task_create(T0, "Write spec", None).unwrap();
    let a2 = e.task_create(T0, "Review PR", None).unwrap();

    let a = e.start_focus(T0, Some(a1.clone())).unwrap();
    deliver(&e, &screen, true, a);
    run(&mut e, &screen, T0, T0 + MIN);
    let a = e.pause(T0 + MIN).unwrap();
    deliver(&e, &screen, true, a);
    run(&mut e, &screen, T0 + MIN, T0 + 2 * MIN);
    let a = e.resume(T0 + 2 * MIN).unwrap();
    deliver(&e, &screen, true, a);
    run(&mut e, &screen, T0 + 2 * MIN, T0 + 3 * MIN);
    let a = e.start_focus(T0 + 3 * MIN, Some(a2.clone())).unwrap();
    deliver(&e, &screen, true, a);
    run(&mut e, &screen, T0 + 3 * MIN, T0 + 4 * MIN);
    let a = e.link_run(T0 + 4 * MIN, a1).unwrap();
    deliver(&e, &screen, true, a);
    run(&mut e, &screen, T0 + 4 * MIN, T0 + 5 * MIN);
    let a = e
        .start_focus_in(T0 + 5 * MIN, None, Some("Admin".into()))
        .unwrap();
    deliver(&e, &screen, true, a);
    run(&mut e, &screen, T0 + 5 * MIN, T0 + 6 * MIN);
    assert_eq!(screen.titles(), ["Focus started"], "one run, one alert");

    let a = e.finish(T0 + 6 * MIN).unwrap();
    deliver(&e, &screen, true, a);
    run(&mut e, &screen, T0 + 6 * MIN, T0 + 7 * MIN);
    let a = e.start_focus(T0 + 7 * MIN, Some(a2)).unwrap();
    deliver(&e, &screen, true, a);
    assert_eq!(
        screen.titles(),
        ["Focus started", "Focus started"],
        "a new run after Finish is a new start"
    );

    run(&mut e, &screen, T0 + 7 * MIN, T0 + 33 * MIN);
    let a = e.start_focus(T0 + 33 * MIN, None).unwrap();
    deliver(&e, &screen, true, a);
    assert_eq!(
        screen.titles(),
        [
            "Focus started",
            "Focus started",
            "Focus done",
            "Focus started"
        ],
        "starting the next run straight from Outside cycle is a new start too"
    );
}

#[test]
fn a_break_without_a_water_card_alerts_only_the_break() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let screen = Screen::default();
    water_off(&mut e, T0);
    e.start_focus(T0, None).unwrap();
    run(&mut e, &screen, T0, T0 + 25 * MIN);
    let a = e.start_break(T0 + 26 * MIN).unwrap();
    deliver(&e, &screen, true, a);
    assert_eq!(screen.titles(), ["Focus done", "Break started"]);
    assert!(e.snapshot(T0 + 26 * MIN).unwrap().water.nudge.is_none());

    // Water back on, but a drink a moment ago: the interval hasn't passed, so no water line.
    let mut e = Engine::open_in_memory(T0).unwrap();
    let screen = Screen::default();
    e.start_focus(T0, None).unwrap();
    run(&mut e, &screen, T0, T0 + 25 * MIN);
    e.water_log(T0 + 25 * MIN, WaterKind::Drank, None).unwrap();
    let a = e.start_break(T0 + 26 * MIN).unwrap();
    deliver(&e, &screen, true, a);
    assert_eq!(screen.titles(), ["Focus done", "Break started"]);
}

#[test]
fn a_timed_water_reminder_alerts_once_per_card_and_follows_the_water_settings() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let screen = Screen::default();
    timed(&mut e, T0, Some(30), true);

    run(&mut e, &screen, T0, T0 + 29 * MIN);
    assert!(screen.titles().is_empty(), "not before the cadence");
    run(&mut e, &screen, T0 + 29 * MIN, T0 + 31 * MIN);
    assert_eq!(screen.titles(), ["Time for water"]);

    run(&mut e, &screen, T0 + 31 * MIN, T0 + 3 * 60 * MIN);
    assert_eq!(
        screen.titles(),
        ["Time for water"],
        "an unanswered card never stacks another alert"
    );

    let nudge = e.snapshot(T0 + 180 * MIN).unwrap().water.nudge.unwrap();
    e.water_log(T0 + 180 * MIN, WaterKind::Drank, Some(nudge.id.as_str()))
        .unwrap();
    run(&mut e, &screen, T0 + 180 * MIN, T0 + 211 * MIN);
    assert_eq!(screen.titles(), ["Time for water", "Time for water"]);

    let nudge = e.snapshot(T0 + 211 * MIN).unwrap().water.nudge.unwrap();
    e.water_log(T0 + 211 * MIN, WaterKind::Skip, Some(nudge.id.as_str()))
        .unwrap();
    timed(&mut e, T0 + 211 * MIN, None, true);
    run(&mut e, &screen, T0 + 211 * MIN, T0 + 400 * MIN);
    assert_eq!(
        screen.titles().len(),
        2,
        "timed reminders off means no water alerts"
    );
}

#[test]
fn a_timed_reminder_outside_work_hours_sends_nothing() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let screen = Screen::default();
    timed(&mut e, T0, Some(30), true);
    // A one-minute window that the next few hours never enter, whatever the local zone.
    let local = {
        use chrono::{Local, TimeZone, Timelike};
        let t = Local.timestamp_millis_opt(T0).unwrap();
        (t.hour() * 60 + t.minute()) as i64
    };
    let start = (local + 12 * 60) % (24 * 60);
    e.water_hours(Some((start, (start + 1) % (24 * 60))))
        .unwrap();
    run(&mut e, &screen, T0, T0 + 6 * 60 * MIN);
    assert!(screen.titles().is_empty());
}

#[test]
fn turned_off_sends_nothing_and_turning_on_never_replays_old_alerts() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let screen = Screen::default();

    let a = e.start_focus(T0, None).unwrap();
    deliver(&e, &screen, false, a);
    let mut t = T0;
    while t < T0 + 31 * MIN {
        t += 15 * SEC;
        let a = e.tick(t).unwrap();
        deliver(&e, &screen, false, a);
    }
    assert!(
        screen.titles().is_empty(),
        "nothing reaches the OS while off"
    );
    let snap = e.snapshot(t).unwrap();
    assert_eq!((snap.today.pomodoros, snap.badge), (1, true));

    run(&mut e, &screen, t, t + 30 * MIN);
    assert!(
        screen.titles().is_empty(),
        "turning on later never replays the focus start, focus done or +5 reminder"
    );

    let a = e.start_break(t + 30 * MIN).unwrap();
    deliver(&e, &screen, true, a);
    assert_eq!(screen.titles(), ["Break started · time for water"]);
}

#[test]
fn a_break_due_during_sleep_alerts_once_and_a_relaunch_alerts_nothing_new() {
    let dir = std::env::temp_dir().join(format!("wt-nau395-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("alerts.db");
    let _ = std::fs::remove_file(&path);
    let screen = Screen::default();
    {
        let mut e = Engine::open(&path, T0).unwrap();
        water_off(&mut e, T0);
        let a = e.start_focus(T0, None).unwrap();
        deliver(&e, &screen, true, a);
        run(&mut e, &screen, T0, T0 + 25 * MIN);
        let a = e.start_break(T0 + 25 * MIN).unwrap();
        deliver(&e, &screen, true, a);
        // Asleep for 40 minutes: the first tick after wake ends the break once.
        let a = e.tick(T0 + 65 * MIN).unwrap();
        deliver(&e, &screen, true, a);
        let a = e.tick(T0 + 65 * MIN + SEC).unwrap();
        deliver(&e, &screen, true, a);
    }
    assert_eq!(
        screen.titles(),
        ["Focus started", "Focus done", "Break started", "Break over"]
    );
    {
        let reopen = T0 + 66 * MIN;
        let mut e = Engine::open(&path, reopen).unwrap();
        let a = e.launch(reopen).unwrap();
        deliver(&e, &screen, true, a);
        run(&mut e, &screen, reopen, reopen + 10 * MIN);
    }
    assert_eq!(screen.titles().len(), 4, "relaunch sends nothing again");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_switch_is_saved_on_this_computer_and_defaults_to_on() {
    let dir = std::env::temp_dir().join(format!("wt-nau395-prefs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    assert!(NotifyPrefs::load(&dir).enabled(), "on when never set");
    NotifyPrefs::load(&dir).set_enabled(false).unwrap();
    assert!(
        !NotifyPrefs::load(&dir).enabled(),
        "off survives a relaunch"
    );
    NotifyPrefs::load(&dir).set_enabled(true).unwrap();
    assert!(NotifyPrefs::load(&dir).enabled());

    std::fs::write(dir.join("notifications.json"), b"{not json").unwrap();
    assert!(
        NotifyPrefs::load(&dir).enabled(),
        "an unreadable file means on"
    );

    let missing = dir.join("gone");
    let prefs = NotifyPrefs::load(&missing);
    assert!(
        prefs.set_enabled(false).is_err(),
        "a failed save is an error"
    );
    assert!(prefs.enabled(), "and leaves the live value as it was");
    let _ = std::fs::remove_dir_all(&dir);
}
