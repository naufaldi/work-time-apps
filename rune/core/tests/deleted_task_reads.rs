//! A to-do deleted on another computer (a synced tombstone) reads as untitled everywhere,
//! keeps its minutes and Pomodoros, and never stops a running focus (US-128, TRD §6.3).
use rusqlite::Connection;
use work_time_core::engine::Engine;

const MIN: i64 = 60_000;
const STEP: i64 = 10_000;
// 2026-12-15 09:00:00 UTC
const T0: i64 = 1_797_325_200_000;

fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + STEP;
    while t < to {
        e.tick(t).unwrap();
        t += STEP;
    }
    e.tick(to).unwrap();
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("wt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("work-time.db")
}

fn delete_by_sync(db: &std::path::Path, id: &str) {
    let c = Connection::open(db).unwrap();
    c.execute("UPDATE sync_state SET applying = 1 WHERE id = 1", [])
        .unwrap();
    c.execute("UPDATE tasks SET deleted = 1 WHERE id = ?1", [id])
        .unwrap();
    c.execute("UPDATE sync_state SET applying = 0 WHERE id = 1", [])
        .unwrap();
}

#[test]
fn history_shows_a_deleted_tasks_sessions_as_untitled_with_the_same_totals() {
    let db = temp_db("del-history");
    let mut e = Engine::open(&db, T0).unwrap();
    let id = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, Some(id.clone())).unwrap();
    run(&mut e, T0, T0 + 25 * MIN + 1_000);
    let now = T0 + 26 * MIN;
    let day = work_time_core::engine::local_day(now);
    let before = e.history(&day, now).unwrap();
    assert_eq!(
        before.selected.entries[0].task_title.as_deref(),
        Some("Write spec")
    );
    let stats = e.day_stats(now).unwrap();

    delete_by_sync(&db, &id);

    let after = e.history(&day, now).unwrap();
    assert_eq!(after.selected.entries[0].task_title, None, "untitled now");
    assert_eq!(after.selected.focus_ms, before.selected.focus_ms);
    assert_eq!(after.selected.pomodoros, before.selected.pomodoros);
    assert_eq!(after.days, before.days);
    assert_eq!(e.day_stats(now).unwrap(), stats, "totals unchanged");
    assert!(e.tasks().unwrap().is_empty());
}

#[test]
fn a_running_focus_whose_task_is_deleted_elsewhere_keeps_running_as_untitled() {
    let db = temp_db("del-running");
    let mut e = Engine::open(&db, T0).unwrap();
    let id = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, Some(id.clone())).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    let before = e.snapshot(T0 + 10 * MIN).unwrap();

    delete_by_sync(&db, &id);
    e.tick(T0 + 10 * MIN + STEP).unwrap();

    let s = e.snapshot(T0 + 10 * MIN + STEP).unwrap();
    assert_eq!(s.phase, "focus");
    assert_eq!(s.deadline_ms, before.deadline_ms, "deadline unchanged");
    assert_eq!(s.session_id, before.session_id);
    assert_eq!(s.task_id, None, "the run reads untitled");
    assert_eq!(s.task_title, None);

    run(&mut e, T0 + 10 * MIN + STEP, T0 + 25 * MIN + 1_000);
    let done = e.snapshot(T0 + 25 * MIN + 1_000).unwrap();
    assert_eq!(done.phase, "focusOver");
    assert_eq!(done.today.pomodoros, 1, "the Pomodoro is still credited");
    assert_eq!(done.today.focus_ms, 25 * MIN);
    assert_eq!(done.task_title, None);
}

#[test]
fn naming_a_run_whose_task_was_deleted_carries_its_time_over_like_an_untitled_run() {
    let db = temp_db("del-relink");
    let mut e = Engine::open(&db, T0).unwrap();
    let gone = e.task_create(T0, "Old", None).unwrap();
    let next = e.task_create(T0, "New", None).unwrap();
    e.start_focus(T0, Some(gone.clone())).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    delete_by_sync(&db, &gone);
    e.start_focus(T0 + 10 * MIN, Some(next.clone())).unwrap();
    let s = e.snapshot(T0 + 10 * MIN).unwrap();
    assert_eq!(s.task_id.as_deref(), Some(next.as_str()));
    assert_eq!(s.deadline_ms, Some(T0 + 25 * MIN), "timer untouched");
    run(&mut e, T0 + 10 * MIN, T0 + 25 * MIN + 1_000);
    let tasks = e.tasks().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "New");
    assert_eq!(tasks[0].pomodoros, 1);
    assert_eq!(tasks[0].focus_ms, 25 * MIN, "the whole run carried over");
}

#[test]
fn naming_a_run_after_its_to_do_was_deleted_keeps_earlier_to_dos_time() {
    let db = temp_db("del-relink-multi");
    let mut e = Engine::open(&db, T0).unwrap();
    let write = e.task_create(T0, "Write spec", None).unwrap();
    let plan = e.task_create(T0, "Plan sprint", None).unwrap();
    let old = e.task_create(T0, "Old idea", None).unwrap();
    e.start_focus(T0, Some(write.clone())).unwrap();
    run(&mut e, T0, T0 + 5 * MIN);
    e.start_focus(T0 + 5 * MIN, Some(plan.clone())).unwrap();
    run(&mut e, T0 + 5 * MIN, T0 + 10 * MIN);
    delete_by_sync(&db, &plan);
    e.start_focus(T0 + 10 * MIN, Some(old.clone())).unwrap();
    run(&mut e, T0 + 10 * MIN, T0 + 25 * MIN + 1_000);
    let tasks = e.tasks().unwrap();
    let ms = |id: &str| tasks.iter().find(|t| t.id == id).unwrap().focus_ms;
    assert_eq!(ms(&write), 5 * MIN, "Write spec keeps its 5 minutes");
    assert_eq!(ms(&old), 20 * MIN, "the deleted to-do's part carries over");
    assert_eq!(e.day_stats(T0 + 26 * MIN).unwrap().focus_ms, 25 * MIN);
}
