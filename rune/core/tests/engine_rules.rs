//! Counting rules from the product spec, driven through the engine with a fake clock.
use work_time_core::engine::Engine;
use work_time_core::model::{Alert, GapAnswer};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

/// Ticks every second like the scheduler does, from `from` (exclusive) to `to` (inclusive).
fn run(e: &mut Engine, from: i64, to: i64) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut t = from + SEC;
    while t <= to {
        alerts.extend(e.tick(t).unwrap());
        t += SEC;
    }
    alerts
}

fn task(e: &Engine, id: &str) -> work_time_core::model::TaskView {
    e.tasks().unwrap().into_iter().find(|t| t.id == id).unwrap()
}

fn fresh() -> Engine {
    Engine::open_in_memory(T0).unwrap()
}

#[test]
fn stopping_at_18_minutes_records_partial_minutes_and_zero_pomodoros() {
    let mut e = fresh();
    let a = e.task_create(T0, "Fix login bug", Some(2)).unwrap();
    e.start_focus(T0, Some(a.clone())).unwrap();
    run(&mut e, T0, T0 + 18 * MIN);
    e.finish(T0 + 18 * MIN).unwrap();
    let t = task(&e, &a);
    assert_eq!(
        (t.pomodoros, t.focus_ms, t.partial_ms),
        (0, 18 * MIN, 18 * MIN)
    );
    assert_eq!(e.snapshot(T0 + 18 * MIN).unwrap().phase, "idle");
    // Time passing past the old deadline never credits a partial session.
    run(&mut e, T0 + 18 * MIN, T0 + 30 * MIN);
    assert_eq!(task(&e, &a).pomodoros, 0);
    assert_eq!(e.day_stats(T0 + 30 * MIN).unwrap().pomodoros, 0);
}

#[test]
fn a_full_25_minutes_credits_exactly_one_pomodoro_once() {
    let mut e = fresh();
    let a = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, Some(a.clone())).unwrap();
    let alerts = run(&mut e, T0, T0 + 26 * MIN);
    let done: Vec<_> = alerts
        .iter()
        .filter(|a| matches!(a, Alert::FocusDone { .. }))
        .collect();
    assert_eq!(done.len(), 1, "one Focus done notification");
    let t = task(&e, &a);
    assert_eq!((t.pomodoros, t.focus_ms, t.partial_ms), (1, 25 * MIN, 0));
    // Finishing, quitting and reconciling again never adds a second credit.
    e.finish(T0 + 26 * MIN).unwrap();
    e.confirm_quit(T0 + 27 * MIN).unwrap();
    e.launch(T0 + 28 * MIN).unwrap();
    assert_eq!(task(&e, &a).pomodoros, 1);
    assert_eq!(e.day_stats(T0 + 28 * MIN).unwrap().pomodoros, 1);
}

#[test]
fn credit_survives_reopening_the_database() {
    let dir = std::env::temp_dir().join(format!("wt-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("reopen.db");
    let _ = std::fs::remove_file(&path);
    let a;
    {
        let mut e = Engine::open(&path, T0).unwrap();
        a = e.task_create(T0, "Write spec", None).unwrap();
        e.start_focus(T0, Some(a.clone())).unwrap();
        run(&mut e, T0, T0 + 25 * MIN);
        assert_eq!(e.snapshot(T0 + 25 * MIN).unwrap().phase, "focusOver");
    }
    let mut e = Engine::open(&path, T0 + 25 * MIN + 10 * SEC).unwrap();
    let alerts = e.launch(T0 + 25 * MIN + 10 * SEC).unwrap();
    assert!(alerts.is_empty(), "no repeat Focus done after reopening");
    assert_eq!(task(&e, &a).pomodoros, 1);
    assert_eq!(
        e.snapshot(T0 + 25 * MIN + 10 * SEC).unwrap().phase,
        "focusOver"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pause_delays_completion_and_is_not_counted() {
    let mut e = fresh();
    let a = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, Some(a.clone())).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    e.pause(T0 + 10 * MIN).unwrap();
    run(&mut e, T0 + 10 * MIN, T0 + 13 * MIN);
    e.resume(T0 + 13 * MIN).unwrap();
    let alerts = run(&mut e, T0 + 13 * MIN, T0 + 28 * MIN - SEC);
    assert!(
        alerts.is_empty(),
        "nothing fires at the original 25-minute mark"
    );
    assert_eq!(e.snapshot(T0 + 28 * MIN - SEC).unwrap().phase, "focus");
    run(&mut e, T0 + 28 * MIN - SEC, T0 + 28 * MIN);
    let t = task(&e, &a);
    assert_eq!((t.pomodoros, t.focus_ms), (1, 25 * MIN));
}

#[test]
fn paused_past_the_deadline_then_finished_stays_partial() {
    let mut e = fresh();
    let a = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, Some(a.clone())).unwrap();
    run(&mut e, T0, T0 + 18 * MIN);
    e.pause(T0 + 18 * MIN).unwrap();
    run(&mut e, T0 + 18 * MIN, T0 + 40 * MIN);
    e.finish(T0 + 40 * MIN).unwrap();
    let t = task(&e, &a);
    assert_eq!(
        (t.pomodoros, t.focus_ms, t.partial_ms),
        (0, 18 * MIN, 18 * MIN)
    );
}

#[test]
fn outside_cycle_gets_one_quiet_reminder_then_a_badge() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 25 * MIN);
    let snap = e.snapshot(T0 + 29 * MIN).unwrap();
    assert_eq!((snap.phase, snap.badge), ("focusOver", false));
    let alerts = run(&mut e, T0 + 25 * MIN, T0 + 60 * MIN);
    let reminders = alerts
        .iter()
        .filter(|a| matches!(a, Alert::Reminder { .. }))
        .count();
    assert_eq!(reminders, 1, "exactly one reminder over 35 minutes");
    let snap = e.snapshot(T0 + 60 * MIN).unwrap();
    assert!(snap.badge);
    assert_eq!(
        snap.today.focus_ms,
        25 * MIN,
        "Outside cycle adds no focus time"
    );
    e.start_break(T0 + 60 * MIN).unwrap();
    assert!(!e.snapshot(T0 + 60 * MIN).unwrap().badge);
}

#[test]
fn start_break_runs_a_full_five_minutes_from_the_click_and_extra_focus_is_set_not_added() {
    let mut e = fresh();
    let a = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, Some(a.clone())).unwrap();
    run(&mut e, T0, T0 + 32 * MIN);
    e.start_break(T0 + 32 * MIN).unwrap();
    e.start_break(T0 + 32 * MIN + SEC).unwrap(); // double click is a no-op
    let snap = e.snapshot(T0 + 33 * MIN).unwrap();
    assert_eq!(snap.phase, "break");
    assert_eq!(snap.break_deadline_ms, Some(T0 + 37 * MIN));
    let edit = snap.gap_edit.unwrap();
    assert_eq!(edit.max_minutes, 7);
    assert_eq!(edit.task_title.as_deref(), Some("Write spec"));

    assert!(
        e.set_extra_focus(&edit.gap_id, 8).is_err(),
        "above the gap is rejected"
    );
    e.set_extra_focus(&edit.gap_id, 5).unwrap();
    e.set_extra_focus(&edit.gap_id, 7).unwrap();
    let t = task(&e, &a);
    assert_eq!(
        (t.pomodoros, t.focus_ms),
        (1, 32 * MIN),
        "7 replaces 5, still one Pomodoro"
    );

    let alerts = run(&mut e, T0 + 33 * MIN, T0 + 37 * MIN);
    assert_eq!(
        alerts
            .iter()
            .filter(|a| matches!(a, Alert::BreakOver { .. }))
            .count(),
        1
    );
    assert_eq!(e.snapshot(T0 + 37 * MIN).unwrap().phase, "breakOver");
    assert!(
        run(&mut e, T0 + 37 * MIN, T0 + 50 * MIN).is_empty(),
        "nothing starts by itself"
    );
    assert_eq!(e.snapshot(T0 + 50 * MIN).unwrap().phase, "breakOver");
}

#[test]
fn skipping_the_edit_keeps_25_minutes_and_start_focus_closes_the_gap() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 32 * MIN);
    e.start_focus(T0 + 32 * MIN, None).unwrap();
    let s = e.snapshot(T0 + 32 * MIN).unwrap();
    assert_eq!(s.phase, "focus");
    assert_eq!(s.deadline_ms, Some(T0 + 57 * MIN));
    assert_eq!(s.today.focus_ms, 25 * MIN);
    assert!(
        e.start_break(T0 + 33 * MIN).is_err(),
        "no break during focus"
    );
}

#[test]
fn break_cannot_be_cut_short_by_start_focus() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 25 * MIN);
    e.start_break(T0 + 25 * MIN).unwrap();
    assert!(e.start_focus(T0 + 26 * MIN, None).is_err());
}

#[test]
fn quitting_during_a_break_keeps_its_deadline_and_ends_silently_on_relaunch() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 25 * MIN);
    e.start_break(T0 + 25 * MIN).unwrap();
    e.confirm_quit(T0 + 27 * MIN).unwrap();
    // Relaunch at 3:00 into the break: still running with the original end.
    let s = e.snapshot(T0 + 28 * MIN).unwrap();
    assert_eq!(
        (s.phase, s.break_deadline_ms),
        ("break", Some(T0 + 30 * MIN))
    );
    // Relaunch after the end: Outside cycle, no notification.
    let alerts = e.launch(T0 + 40 * MIN).unwrap();
    assert!(alerts.is_empty());
    assert_eq!(e.snapshot(T0 + 40 * MIN).unwrap().phase, "breakOver");
}

#[test]
fn quit_at_18_minutes_is_partial_and_never_prompts_on_relaunch() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 18 * MIN);
    e.confirm_quit(T0 + 18 * MIN).unwrap();
    e.launch(T0 + 60 * MIN).unwrap();
    let s = e.snapshot(T0 + 60 * MIN).unwrap();
    assert_eq!(s.phase, "idle");
    assert_eq!((s.today.pomodoros, s.today.partial_ms), (0, 18 * MIN));
}

#[test]
fn deadline_passing_while_quit_confirm_is_open_counts_as_completed() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 24 * MIN + 50 * SEC);
    // Confirm arrives 30 s later, after 0:00, before any tick completed the focus.
    e.confirm_quit(T0 + 25 * MIN + 20 * SEC).unwrap();
    let s = e.snapshot(T0 + 26 * MIN).unwrap();
    assert_eq!(
        (s.today.pomodoros, s.today.focus_ms, s.today.partial_ms),
        (1, 25 * MIN, 0)
    );
}

#[test]
fn untitled_run_named_later_moves_all_elapsed_minutes() {
    let mut e = fresh();
    let a = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 8 * MIN);
    let before = e.snapshot(T0 + 8 * MIN).unwrap().deadline_ms;
    e.start_focus(T0 + 8 * MIN, Some(a.clone())).unwrap();
    assert_eq!(
        e.snapshot(T0 + 8 * MIN).unwrap().deadline_ms,
        before,
        "deadline unchanged"
    );
    run(&mut e, T0 + 8 * MIN, T0 + 25 * MIN);
    let t = task(&e, &a);
    assert_eq!((t.pomodoros, t.focus_ms), (1, 25 * MIN));
}

#[test]
fn switching_tasks_mid_focus_splits_time_and_credit_goes_to_the_last() {
    let mut e = fresh();
    let a = e.task_create(T0, "A", None).unwrap();
    let b = e.task_create(T0, "B", None).unwrap();
    e.start_focus(T0, Some(a.clone())).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    e.start_focus(T0 + 10 * MIN, Some(b.clone())).unwrap();
    run(&mut e, T0 + 10 * MIN, T0 + 25 * MIN);
    let (ta, tb) = (task(&e, &a), task(&e, &b));
    assert_eq!((ta.pomodoros, ta.focus_ms), (0, 10 * MIN));
    assert_eq!((tb.pomodoros, tb.focus_ms), (1, 15 * MIN));
}

#[test]
fn adding_a_task_mid_run_leaves_the_deadline_alone() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 3 * MIN);
    let before = e.snapshot(T0 + 3 * MIN).unwrap();
    e.task_create(T0 + 3 * MIN, "Jot from the scene", Some(1))
        .unwrap();
    let after = e.snapshot(T0 + 3 * MIN).unwrap();
    assert_eq!(before.deadline_ms, after.deadline_ms);
    assert_eq!(after.phase, "focus");
}

#[test]
fn effort_persists_after_check_off() {
    let mut e = fresh();
    let a = e.task_create(T0, "Write spec", Some(2)).unwrap();
    let mut t = T0;
    for _ in 0..2 {
        e.start_focus(t, Some(a.clone())).unwrap();
        run(&mut e, t, t + 25 * MIN);
        e.start_break(t + 25 * MIN).unwrap();
        run(&mut e, t + 25 * MIN, t + 30 * MIN);
        t += 30 * MIN;
    }
    e.start_focus(t, Some(a.clone())).unwrap();
    run(&mut e, t, t + 10 * MIN);
    e.finish(t + 10 * MIN).unwrap();
    e.task_set_done(t + 11 * MIN, &a, true).unwrap();
    let v = task(&e, &a);
    assert!(v.done_at.is_some());
    assert_eq!(
        (v.pomodoros, v.focus_ms, v.partial_ms, v.estimate),
        (2, 60 * MIN, 10 * MIN, Some(2))
    );
}

#[test]
fn titles_and_estimates_are_validated() {
    let mut e = fresh();
    assert!(e.task_create(T0, "   ", None).is_err());
    assert!(e.task_create(T0, &"x".repeat(121), None).is_err());
    assert!(e.task_create(T0, &"x".repeat(120), None).is_ok());
    assert!(e.task_create(T0, "ok", Some(5)).is_err());
    assert!(e.task_create(T0, "ok", Some(0)).is_err());
}

// --- Interruption recovery (P5, US-114) ---

#[test]
fn a_sleep_mid_focus_freezes_the_countdown_until_answered_and_discard_resumes() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    // 30 minutes asleep: the first tick after wake sees a stale heartbeat.
    let wake = T0 + 40 * MIN;
    let alerts = e.tick(wake).unwrap();
    assert!(
        alerts.is_empty(),
        "no Focus done and no credit before answering"
    );
    let s = e.snapshot(wake).unwrap();
    assert_eq!(
        (s.phase, s.away_ms, s.remaining_ms),
        ("gapPending", Some(30 * MIN), Some(15 * MIN))
    );
    run(&mut e, wake, wake + 5 * MIN);
    assert_eq!(e.snapshot(wake + 5 * MIN).unwrap().today.pomodoros, 0);
    // Discard 5 minutes later: 15:00 remain from the answer.
    let answer = wake + 5 * MIN;
    e.resolve_gap(answer, GapAnswer::Discard).unwrap();
    assert_eq!(
        e.snapshot(answer).unwrap().deadline_ms,
        Some(answer + 15 * MIN)
    );
    run(&mut e, answer, answer + 15 * MIN);
    let s = e.snapshot(answer + 15 * MIN).unwrap();
    assert_eq!(
        (s.phase, s.today.pomodoros, s.today.focus_ms),
        ("focusOver", 1, 25 * MIN)
    );
}

#[test]
fn keep_when_the_deadline_fell_inside_the_gap_credits_at_the_deadline_without_alerts() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    let wake = T0 + 40 * MIN;
    e.tick(wake).unwrap();
    let alerts = e.resolve_gap(wake + MIN, GapAnswer::Keep).unwrap();
    assert!(
        alerts.is_empty(),
        "no Focus done and no reminder: both were already due"
    );
    let s = e.snapshot(wake + MIN).unwrap();
    assert_eq!(
        (s.phase, s.badge, s.gap_start_ms),
        ("focusOver", true, Some(T0 + 25 * MIN))
    );
    assert_eq!((s.today.pomodoros, s.today.focus_ms), (1, 25 * MIN));
    assert!(run(&mut e, wake + MIN, wake + 20 * MIN).is_empty());
}

#[test]
fn keep_before_plus_five_still_sends_the_reminder_once() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 20 * MIN);
    let wake = T0 + 26 * MIN;
    e.tick(wake).unwrap();
    assert!(e.resolve_gap(wake, GapAnswer::Keep).unwrap().is_empty());
    let alerts = run(&mut e, wake, T0 + 40 * MIN);
    assert_eq!(
        alerts,
        vec![Alert::Reminder {
            key: alerts[0].key().to_string()
        }]
    );
    assert_eq!(e.day_stats(T0 + 40 * MIN).unwrap().pomodoros, 1);
}

#[test]
fn keep_a_short_gap_counts_it_but_not_the_time_spent_answering() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    let wake = T0 + 15 * MIN;
    e.tick(wake).unwrap();
    let answer = wake + 11 * MIN;
    e.resolve_gap(answer, GapAnswer::Keep).unwrap();
    assert_eq!(
        e.snapshot(answer).unwrap().deadline_ms,
        Some(answer + 10 * MIN)
    );
    run(&mut e, answer, answer + 10 * MIN);
    let s = e.snapshot(answer + 10 * MIN).unwrap();
    assert_eq!((s.today.pomodoros, s.today.focus_ms), (1, 25 * MIN));
}

#[test]
fn a_crash_and_late_relaunch_prompts_but_a_quick_relaunch_continues() {
    let dir = std::env::temp_dir().join(format!("wt-crash-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("crash.db");
    let _ = std::fs::remove_file(&path);
    {
        let mut e = Engine::open(&path, T0).unwrap();
        e.start_focus(T0, None).unwrap();
        run(&mut e, T0, T0 + 10 * MIN);
        // process dies here without quitting
    }
    {
        let mut e = Engine::open(&path, T0 + 10 * MIN + 30 * SEC).unwrap();
        e.launch(T0 + 10 * MIN + 30 * SEC).unwrap();
        assert_eq!(e.snapshot(T0 + 10 * MIN + 30 * SEC).unwrap().phase, "focus");
        run(&mut e, T0 + 10 * MIN + 30 * SEC, T0 + 12 * MIN);
    }
    let mut e = Engine::open(&path, T0 + 50 * MIN).unwrap();
    assert!(e.launch(T0 + 50 * MIN).unwrap().is_empty());
    assert_eq!(e.snapshot(T0 + 50 * MIN).unwrap().phase, "gapPending");
    assert_eq!(e.day_stats(T0 + 50 * MIN).unwrap().pomodoros, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_paused_focus_is_never_treated_as_a_gap() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 5 * MIN);
    e.pause(T0 + 5 * MIN).unwrap();
    e.tick(T0 + 90 * MIN).unwrap();
    let s = e.snapshot(T0 + 90 * MIN).unwrap();
    assert_eq!(
        (s.phase, s.paused, s.remaining_ms),
        ("focus", true, Some(20 * MIN))
    );
}

#[test]
fn finish_pressed_just_after_zero_counts_the_completed_pomodoro() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 24 * MIN + 59 * SEC);
    // The click lands after 0:00, before the next tick completes the focus.
    e.finish(T0 + 25 * MIN + 400).unwrap();
    let s = e.snapshot(T0 + 25 * MIN + 400).unwrap();
    assert_eq!(
        (s.phase, s.today.pomodoros, s.today.partial_ms),
        ("focusOver", 1, 0)
    );
}
