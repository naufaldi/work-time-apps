//! US-122: the mini window's one action never doubles a run, skips a break or toggles twice.
use work_time_core::engine::Engine;
use work_time_core::mini::{primary_action, run_primary, PrimaryAction};
use work_time_core::model::Phase;

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + SEC;
    while t <= to {
        e.tick(t).unwrap();
        t += SEC;
    }
}

fn sessions(e: &Engine, now: i64) -> (Option<String>, i64) {
    let s = e.snapshot(now).unwrap();
    (s.session_id, s.today.pomodoros)
}

#[test]
fn each_phase_offers_the_same_primary_action_as_the_tray_and_scene() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    assert_eq!(
        primary_action(&e.phase().unwrap()),
        Some(PrimaryAction::StartFocus)
    );
    e.start_focus(T0, None).unwrap();
    assert_eq!(
        primary_action(&e.phase().unwrap()),
        Some(PrimaryAction::Pause)
    );
    e.pause(T0 + MIN).unwrap();
    assert_eq!(
        primary_action(&e.phase().unwrap()),
        Some(PrimaryAction::Resume)
    );
    e.resume(T0 + 2 * MIN).unwrap();
    run(&mut e, T0 + 2 * MIN, T0 + 27 * MIN);
    assert_eq!(
        primary_action(&e.phase().unwrap()),
        Some(PrimaryAction::StartBreak)
    );
    e.start_break(T0 + 28 * MIN).unwrap();
    assert_eq!(primary_action(&e.phase().unwrap()), None);
    run(&mut e, T0 + 28 * MIN, T0 + 34 * MIN);
    assert!(matches!(e.phase().unwrap(), Phase::BreakOver { .. }));
    assert_eq!(
        primary_action(&e.phase().unwrap()),
        Some(PrimaryAction::StartFocus)
    );
}

#[test]
fn double_click_on_start_focus_starts_one_run_and_does_not_pause_it() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    run_primary(&mut e, T0, PrimaryAction::StartFocus).unwrap();
    let first = sessions(&e, T0);
    run_primary(&mut e, T0 + 200, PrimaryAction::StartFocus).unwrap();
    let s = e.snapshot(T0 + 200).unwrap();
    assert_eq!((s.session_id.clone(), s.today.pomodoros), first);
    assert_eq!(s.phase, "focus");
    assert!(
        !s.paused,
        "a second Start focus click must not pause the run"
    );
}

#[test]
fn double_click_on_pause_stays_paused() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    e.start_focus(T0, None).unwrap();
    run_primary(&mut e, T0 + MIN, PrimaryAction::Pause).unwrap();
    run_primary(&mut e, T0 + MIN + 150, PrimaryAction::Pause).unwrap();
    assert!(e.snapshot(T0 + MIN + 150).unwrap().paused);
}

#[test]
fn stale_start_focus_after_the_run_ended_does_not_skip_the_break_or_start_a_second_run() {
    // The mini showed "Start focus" (break over), but the main window already started a run
    // that has since reached 25:00. The stale click must not end the gap and start another run.
    let mut e = Engine::open_in_memory(T0).unwrap();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 26 * MIN);
    let before = e.snapshot(T0 + 26 * MIN).unwrap();
    assert_eq!(before.phase, "focusOver");
    run_primary(&mut e, T0 + 26 * MIN + SEC, PrimaryAction::StartFocus).unwrap();
    let after = e.snapshot(T0 + 26 * MIN + SEC).unwrap();
    assert_eq!(after.phase, "focusOver");
    assert_eq!(after.session_id, before.session_id);
    assert_eq!(after.today.pomodoros, 1);
}

#[test]
fn stale_pause_after_the_deadline_passed_changes_nothing() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 25 * MIN - SEC);
    // The mini still shows "Pause"; the click is the first input past 25:00.
    let out = run_primary(&mut e, T0 + 25 * MIN + 2 * SEC, PrimaryAction::Pause).unwrap();
    let s = e.snapshot(T0 + 25 * MIN + 2 * SEC).unwrap();
    assert_eq!(s.phase, "focusOver");
    assert!(!s.paused);
    assert_eq!(s.today.pomodoros, 1);
    assert!(!out.show_main);
}

#[test]
fn start_break_clicked_twice_keeps_one_break() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 26 * MIN);
    run_primary(&mut e, T0 + 26 * MIN, PrimaryAction::StartBreak).unwrap();
    let a = e.snapshot(T0 + 26 * MIN).unwrap();
    run_primary(&mut e, T0 + 26 * MIN + 300, PrimaryAction::StartBreak).unwrap();
    let b = e.snapshot(T0 + 26 * MIN + 300).unwrap();
    assert_eq!(a.phase, "break");
    assert_eq!(a.break_deadline_ms, b.break_deadline_ms);
}

#[test]
fn away_prompt_only_brings_the_main_window_forward() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 2 * MIN);
    // A silence longer than a minute (sleep) leaves a keep/discard question.
    e.tick(T0 + 10 * MIN).unwrap();
    assert_eq!(e.snapshot(T0 + 10 * MIN).unwrap().phase, "gapPending");
    let before = e.snapshot(T0 + 10 * MIN).unwrap();
    let out = run_primary(&mut e, T0 + 10 * MIN, PrimaryAction::ShowMain).unwrap();
    assert!(out.show_main);
    let after = e.snapshot(T0 + 10 * MIN).unwrap();
    assert_eq!(after.phase, "gapPending");
    assert_eq!(after.today, before.today);
}
