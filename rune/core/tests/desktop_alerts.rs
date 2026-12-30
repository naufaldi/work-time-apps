//! Desktop alert content and tray badge state across the timer transitions.
use work_time_core::engine::Engine;
use work_time_core::model::Alert;
use work_time_core::notify::alert_message;
use work_time_core::tray::{tray_icon_kind, TrayIconKind};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
const T0: i64 = 1_797_238_800_000;

fn run(e: &mut Engine, from: i64, to: i64) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut t = from + SEC;
    while t <= to {
        alerts.extend(e.tick(t).unwrap());
        t += SEC;
    }
    alerts
}

fn reminders(alerts: &[Alert]) -> usize {
    alerts
        .iter()
        .filter(|a| matches!(a, Alert::Reminder { .. }))
        .count()
}

#[test]
fn only_the_missed_focus_reminder_is_marked_silent() {
    let named = alert_message(&Alert::FocusDone {
        key: "focus-done:s1".into(),
        task_title: Some("Write spec".into()),
    });
    assert_eq!(named.title, "Focus done");
    assert_eq!(
        named.body,
        "+1 Pomodoro on Write spec. Start break when you're ready."
    );
    assert!(!named.silent);

    let untitled = alert_message(&Alert::FocusDone {
        key: "focus-done:s2".into(),
        task_title: None,
    });
    assert_eq!(untitled.body, "+1 Pomodoro. Start break when you're ready.");
    assert!(!untitled.silent);

    let reminder = alert_message(&Alert::Reminder {
        key: "remind:s1".into(),
    });
    assert_eq!(reminder.title, "Still outside the cycle");
    assert_eq!(
        reminder.body,
        "Focus ended 5 minutes ago. Start break from the tray or the app."
    );
    assert!(reminder.silent);

    let over = alert_message(&Alert::BreakOver {
        key: "break-over:b1".into(),
    });
    assert_eq!(over.title, "Break over");
    assert_eq!(over.body, "Start focus when you're ready.");
    assert!(!over.silent);
}

#[test]
fn tray_badge_shows_after_plus_five_and_clears_on_break_or_new_focus() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    assert_eq!(tray_icon_kind(&e.snapshot(T0).unwrap()), TrayIconKind::Base);

    e.start_focus(T0, None).unwrap();
    let alerts = run(&mut e, T0, T0 + 25 * MIN);
    assert_eq!(
        alerts
            .iter()
            .filter(|a| matches!(a, Alert::FocusDone { .. }))
            .count(),
        1,
        "first alert still fires once"
    );
    let snap = e.snapshot(T0 + 25 * MIN).unwrap();
    assert_eq!((snap.phase, snap.badge), ("focusOver", false));
    assert_eq!(tray_icon_kind(&snap), TrayIconKind::Base);

    let snap = e.snapshot(T0 + 29 * MIN).unwrap();
    assert_eq!((snap.phase, snap.badge), ("focusOver", false));
    let alerts = run(&mut e, T0 + 25 * MIN, T0 + 60 * MIN);
    assert_eq!(reminders(&alerts), 1, "one +5 reminder over 35 minutes");
    assert_eq!(
        alerts
            .iter()
            .filter(|a| matches!(a, Alert::BreakOver { .. }))
            .count(),
        0,
        "no break starts by itself"
    );
    let snap = e.snapshot(T0 + 60 * MIN).unwrap();
    assert_eq!((snap.phase, snap.badge), ("focusOver", true));
    assert_eq!(tray_icon_kind(&snap), TrayIconKind::Badge);
    assert_eq!((snap.today.pomodoros, snap.today.focus_ms), (1, 25 * MIN));

    e.start_break(T0 + 60 * MIN).unwrap();
    let snap = e.snapshot(T0 + 60 * MIN).unwrap();
    assert_eq!((snap.phase, snap.badge), ("break", false));
    assert_eq!(tray_icon_kind(&snap), TrayIconKind::Base);
    assert_eq!(snap.break_deadline_ms, Some(T0 + 65 * MIN));

    let alerts = run(&mut e, T0 + 60 * MIN, T0 + 65 * MIN);
    assert_eq!(reminders(&alerts), 0, "no reminder while on break");
    assert_eq!(
        alerts
            .iter()
            .filter(|a| matches!(a, Alert::BreakOver { .. }))
            .count(),
        1
    );

    let second_focus = T0 + 66 * MIN;
    e.start_focus(second_focus, None).unwrap();
    let alerts = run(&mut e, second_focus, second_focus + 32 * MIN);
    assert_eq!(reminders(&alerts), 1, "second cycle reminder once");
    let snap = e.snapshot(second_focus + 32 * MIN).unwrap();
    assert_eq!((snap.phase, snap.badge), ("focusOver", true));
    assert_eq!(tray_icon_kind(&snap), TrayIconKind::Badge);

    let new_focus = second_focus + 32 * MIN;
    e.start_focus(new_focus, None).unwrap();
    let snap = e.snapshot(new_focus).unwrap();
    assert_eq!((snap.phase, snap.badge), ("focus", false));
    assert_eq!(tray_icon_kind(&snap), TrayIconKind::Base);
    assert_eq!((snap.today.pomodoros, snap.today.focus_ms), (2, 50 * MIN));
    assert_eq!(
        reminders(&run(&mut e, new_focus, new_focus + 20 * MIN)),
        0,
        "a new focus closes the gap and never repeats the old reminder"
    );
}

#[test]
fn reminder_badge_persists_without_repeating_after_relaunch() {
    let dir = std::env::temp_dir().join(format!("wt-relaunch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("relaunch.db");
    let _ = std::fs::remove_file(&path);
    {
        let mut e = Engine::open(&path, T0).unwrap();
        e.start_focus(T0, None).unwrap();
        let alerts = run(&mut e, T0, T0 + 31 * MIN);
        assert_eq!(reminders(&alerts), 1);
        assert_eq!(
            tray_icon_kind(&e.snapshot(T0 + 31 * MIN).unwrap()),
            TrayIconKind::Badge
        );
    }
    {
        let reopen = T0 + 31 * MIN + SEC;
        let mut e = Engine::open(&path, reopen).unwrap();
        assert!(e.launch(reopen).unwrap().is_empty());
        let snap = e.snapshot(reopen).unwrap();
        assert_eq!((snap.phase, snap.badge), ("focusOver", true));
        assert_eq!(tray_icon_kind(&snap), TrayIconKind::Badge);
        let alerts = run(&mut e, reopen, T0 + 90 * MIN);
        assert_eq!(reminders(&alerts), 0, "no repeat after relaunch");
        assert_eq!(e.snapshot(T0 + 90 * MIN).unwrap().today.pomodoros, 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
