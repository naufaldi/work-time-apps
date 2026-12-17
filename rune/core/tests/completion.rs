//! NAU-339: a missed break after 10+ minutes keeps one credit, one quiet reminder and a full
//! break on click, with no overtime credit and no duplicate rows.
use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use work_time_core::engine::Engine;
use work_time_core::model::Alert;

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;

fn local_at(h: u32, m: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(2026, 12, 14)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

fn fresh_db(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "wt-completion-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("work-time.db");
    (dir, db)
}

/// Ticks every second from `from` (exclusive) to `to` (inclusive), collecting alerts.
fn tick_range(e: &mut Engine, from: i64, to: i64, alerts: &mut Vec<Alert>) {
    let mut t = from + SEC;
    while t <= to {
        alerts.extend(e.tick(t).unwrap());
        t += SEC;
    }
}

fn count_focus_done(alerts: &[Alert]) -> usize {
    alerts
        .iter()
        .filter(|a| matches!(a, Alert::FocusDone { .. }))
        .count()
}

fn count_reminders(alerts: &[Alert]) -> usize {
    alerts
        .iter()
        .filter(|a| matches!(a, Alert::Reminder { .. }))
        .count()
}

fn count_break_over(alerts: &[Alert]) -> usize {
    alerts
        .iter()
        .filter(|a| matches!(a, Alert::BreakOver { .. }))
        .count()
}

fn count(db: &std::path::Path, sql: &str) -> i64 {
    Connection::open(db)
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap()
}

fn optional_text(db: &std::path::Path, sql: &str) -> Option<String> {
    Connection::open(db)
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .unwrap()
}

#[test]
fn missed_break_then_start_next_focus_keeps_one_credit_and_records_once() {
    let (dir, db) = fresh_db("next-focus");
    let t0 = local_at(9, 0);
    let deadline = t0 + 25 * MIN;
    let mut e = Engine::open(&db, t0).unwrap();
    let task_id = e.task_create(t0, "Write spec", None).unwrap();
    e.start_focus(t0, Some(task_id.clone())).unwrap();
    let mut alerts = Vec::new();
    tick_range(&mut e, t0, deadline, &mut alerts);
    assert_eq!(count_focus_done(&alerts), 1, "focus end notifies once");
    let done = e.snapshot(deadline).unwrap();
    assert_eq!(done.phase, "focusOver");
    assert_eq!(done.gap_start_ms, Some(deadline));
    assert_eq!(done.task_title.as_deref(), Some("Write spec"));
    assert!(!done.badge);

    // Twelve minutes and thirteen seconds after 25:00: well past the +5 reminder.
    let click_at = deadline + 12 * MIN + 13 * SEC;
    tick_range(&mut e, deadline, click_at, &mut alerts);
    assert_eq!(count_focus_done(&alerts), 1, "no repeated Focus done");
    assert_eq!(count_reminders(&alerts), 1, "one quiet reminder at +5");

    let missed = e.snapshot(click_at).unwrap();
    assert_eq!(missed.phase, "focusOver");
    assert!(missed.badge);
    assert_eq!(missed.session_id, done.session_id);
    assert_eq!(missed.gap_start_ms, Some(deadline));
    assert_eq!(
        (missed.today.pomodoros, missed.today.focus_ms),
        (1, 25 * MIN)
    );
    let t = e
        .tasks()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task_id)
        .unwrap();
    assert_eq!((t.pomodoros, t.focus_ms, t.partial_ms), (1, 25 * MIN, 0));
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM gaps WHERE end IS NULL"),
        1,
        "the Outside-cycle gap stays open until an action"
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM breaks"),
        0,
        "no break starts by itself"
    );
    let session = missed.session_id.clone().unwrap();
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM notifications WHERE key IN ('focus-done:{session}', 'remind:{session}')"
            )
        ),
        2,
        "one focus-done and one reminder key"
    );
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM sessions WHERE id = '{session}' AND outcome = 'completed' AND credited_at = {deadline} AND ended_at = {deadline}"
            )
        ),
        1,
        "the completed session is credited once at its deadline"
    );

    // Start next focus: closes the gap at the click and opens one fresh untitled run.
    let next_alerts = e.start_focus(click_at, None).unwrap();
    assert!(
        matches!(next_alerts.as_slice(), [Alert::FocusStarted { .. }]),
        "starting next focus repeats no old alert, only the new run's start (NAU-395): {next_alerts:?}"
    );
    let next = e.snapshot(click_at).unwrap();
    assert_eq!(next.phase, "focus");
    assert_ne!(next.session_id.as_deref(), Some(session.as_str()));
    assert_eq!(next.task_title, None);
    assert_eq!(next.task_id, None);
    assert_eq!(next.deadline_ms, Some(click_at + 25 * MIN));
    assert_eq!((next.today.pomodoros, next.today.focus_ms), (1, 25 * MIN));
    assert!(!next.badge);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM sessions"), 2);
    assert_eq!(
        optional_text(&db, "SELECT CAST(end AS TEXT) FROM gaps"),
        Some(click_at.to_string())
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM breaks"), 0);
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM notifications WHERE key IN ('focus-done:{session}', 'remind:{session}')"
            )
        ),
        2,
        "starting the next focus adds no alert rows"
    );
    let t = e
        .tasks()
        .unwrap()
        .into_iter()
        .find(|t| t.id == task_id)
        .unwrap();
    assert_eq!((t.pomodoros, t.focus_ms, t.partial_ms), (1, 25 * MIN, 0));

    // A late tick from the old window never touches the new run's records.
    let later = click_at + 10 * MIN;
    tick_range(&mut e, click_at, later, &mut alerts);
    let running = e.snapshot(later).unwrap();
    assert_eq!(running.phase, "focus");
    assert_eq!(running.session_id, next.session_id);
    assert_eq!(
        (running.today.pomodoros, running.today.focus_ms),
        (1, 25 * MIN)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn missed_break_then_start_5_minute_break_is_full_and_credits_no_overtime() {
    let (dir, db) = fresh_db("start-break");
    let t0 = local_at(10, 0);
    let deadline = t0 + 25 * MIN;
    let mut e = Engine::open(&db, t0).unwrap();
    e.start_focus(t0, None).unwrap();
    let mut alerts = Vec::new();
    tick_range(&mut e, t0, deadline, &mut alerts);
    assert_eq!(count_focus_done(&alerts), 1);

    // Eleven and a half minutes after 25:00, untitled run.
    let click_at = deadline + 11 * MIN + 30 * SEC;
    tick_range(&mut e, deadline, click_at, &mut alerts);
    let missed = e.snapshot(click_at).unwrap();
    assert_eq!(missed.phase, "focusOver");
    assert!(missed.badge);
    assert_eq!(missed.task_title, None);
    assert_eq!(missed.gap_start_ms, Some(deadline));
    assert_eq!(
        (missed.today.pomodoros, missed.today.focus_ms),
        (1, 25 * MIN)
    );
    assert_eq!(count_reminders(&alerts), 1);
    let session = missed.session_id.clone().unwrap();

    // Start 5-minute break: full 5:00 from the click, gap closed at the click, no overtime.
    let break_alerts = e.start_break(click_at).unwrap();
    assert!(
        matches!(break_alerts.as_slice(), [Alert::BreakStarted { .. }]),
        "only the new break's start alert (NAU-395): {break_alerts:?}"
    );
    let brk = e.snapshot(click_at).unwrap();
    assert_eq!(brk.phase, "break");
    assert_eq!(brk.break_deadline_ms, Some(click_at + 5 * MIN));
    assert_eq!((brk.today.pomodoros, brk.today.focus_ms), (1, 25 * MIN));
    let edit = brk.gap_edit.clone().unwrap();
    assert_eq!(edit.max_minutes, 11);
    assert_eq!(edit.extra_min, 0);
    assert_eq!(edit.task_title, None);

    // Double click on Start break adds no second break or gap close.
    e.start_break(click_at + 500).unwrap();
    let again = e.snapshot(click_at + 500).unwrap();
    assert_eq!(again.break_deadline_ms, brk.break_deadline_ms);

    assert_eq!(count(&db, "SELECT COUNT(*) FROM sessions"), 1);
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM sessions WHERE id = '{session}' AND outcome = 'completed' AND credited_at = {deadline} AND ended_at = {deadline}"
            )
        ),
        1
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM breaks"), 1);
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM gaps WHERE session_id = '{session}' AND start = {deadline} AND \"end\" = {click_at} AND extra_min = 0"
            )
        ),
        1
    );
    assert_eq!(
        count(
            &db,
            &format!(
                "SELECT COUNT(*) FROM notifications WHERE key IN ('focus-done:{session}', 'remind:{session}')"
            )
        ),
        2
    );

    // The break runs the full five minutes and leaves the manual extra focus unset.
    tick_range(&mut e, click_at, click_at + 4 * MIN, &mut alerts);
    assert_eq!(e.snapshot(click_at + 4 * MIN).unwrap().phase, "break");
    assert_eq!(count_break_over(&alerts), 0);
    tick_range(&mut e, click_at + 4 * MIN, click_at + 5 * MIN, &mut alerts);
    let over = e.snapshot(click_at + 5 * MIN).unwrap();
    assert_eq!(over.phase, "breakOver");
    assert_eq!(count_break_over(&alerts), 1);
    assert_eq!(
        optional_text(
            &db,
            &format!(
                "SELECT CAST(ended_at AS TEXT) FROM breaks WHERE after_session_id = '{session}'"
            )
        ),
        Some((click_at + 5 * MIN).to_string())
    );
    assert_eq!(
        count(
            &db,
            &format!("SELECT COUNT(*) FROM gaps WHERE session_id = '{session}' AND extra_min = 0")
        ),
        1,
        "missed time is not credited as overtime"
    );
    let day = work_time_core::engine::local_day(click_at + 5 * MIN);
    let hist = e.history(&day, click_at + 5 * MIN).unwrap();
    assert_eq!(hist.selected.focus_ms, 25 * MIN);
    assert_eq!(hist.selected.break_ms, 5 * MIN);
    assert_eq!(hist.selected.pomodoros, 1);
    let _ = std::fs::remove_dir_all(dir);
}
