//! Renaming and deleting to-dos from Today (US-128, US-124): effort survives, the timer is never
//! interrupted, and only the open profile's data changes.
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

use work_time_core::model::CommandError;

fn dirty(db: &std::path::Path, id: &str) -> Vec<String> {
    let c = Connection::open(db).unwrap();
    let mut st = c
        .prepare(
            "SELECT field FROM sync_dirty WHERE kind = 'task' AND record_id = ?1 ORDER BY field",
        )
        .unwrap();
    st.query_map([id], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn clear_dirty(db: &std::path::Path) {
    Connection::open(db)
        .unwrap()
        .execute("DELETE FROM sync_dirty", [])
        .unwrap();
}

#[test]
fn renaming_the_running_task_changes_its_title_and_nothing_about_the_timer() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let id = e.task_create(T0, "Draft", Some(2)).unwrap();
    e.start_focus(T0, Some(id.clone())).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    e.pause(T0 + 10 * MIN).unwrap();
    let before = e.snapshot(T0 + 11 * MIN).unwrap();

    e.task_rename(&id, "  Write the spec  ").unwrap();

    let after = e.snapshot(T0 + 11 * MIN).unwrap();
    assert_eq!(after.task_title.as_deref(), Some("Write the spec"));
    assert_eq!(after.phase, before.phase);
    assert_eq!(after.paused, before.paused);
    assert_eq!(after.remaining_ms, before.remaining_ms);
    assert_eq!(after.session_id, before.session_id);
    assert_eq!(after.task_id, before.task_id);
    assert_eq!(after.tasks[0].title, "Write the spec");
    assert_eq!(after.tasks[0].estimate, Some(2));
}

#[test]
fn a_rename_is_validated_and_refuses_missing_tasks() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let id = e.task_create(T0, "Draft", None).unwrap();
    assert!(matches!(
        e.task_rename(&id, "   "),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        e.task_rename(&id, &"x".repeat(121)),
        Err(CommandError::Invalid(_))
    ));
    e.task_rename(&id, &"y".repeat(120)).unwrap();
    assert!(matches!(
        e.task_rename("nope", "Title"),
        Err(CommandError::NotFound(_))
    ));
    e.task_delete(&id).unwrap();
    assert!(matches!(
        e.task_rename(&id, "Back"),
        Err(CommandError::NotFound(_))
    ));
}

#[test]
fn edits_queue_one_sync_change_each_and_an_unchanged_title_queues_none() {
    let db = temp_db("edit-dirty");
    let mut e = Engine::open(&db, T0).unwrap();
    let id = e.task_create(T0, "Draft", None).unwrap();
    clear_dirty(&db);
    e.task_rename(&id, "Draft").unwrap();
    assert!(dirty(&db, &id).is_empty(), "same title is a no-op");
    e.task_rename(&id, "Tulis laporan mingguan").unwrap();
    assert_eq!(dirty(&db, &id), vec!["title"]);
    clear_dirty(&db);
    e.task_delete(&id).unwrap();
    assert_eq!(dirty(&db, &id), vec!["deleted"]);
    clear_dirty(&db);
    assert!(matches!(e.task_delete(&id), Err(CommandError::NotFound(_))));
    assert!(
        dirty(&db, &id).is_empty(),
        "a repeated delete changes nothing"
    );
}

#[test]
fn deleting_a_task_keeps_its_minutes_and_pomodoros_as_untitled() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let id = e.task_create(T0, "Write spec", None).unwrap();
    e.start_focus(T0, Some(id.clone())).unwrap();
    run(&mut e, T0, T0 + 25 * MIN + 1_000);
    e.start_break(T0 + 26 * MIN).unwrap();
    run(&mut e, T0 + 26 * MIN, T0 + 31 * MIN + 1_000);
    e.start_focus(T0 + 32 * MIN, Some(id.clone())).unwrap();
    run(&mut e, T0 + 32 * MIN, T0 + 42 * MIN);
    e.finish(T0 + 42 * MIN).unwrap();
    let now = T0 + 43 * MIN;
    let day = work_time_core::engine::local_day(now);
    let stats = e.day_stats(now).unwrap();
    let before = e.history(&day, now).unwrap();
    assert_eq!(stats.pomodoros, 1);
    assert_eq!(stats.focus_ms, 35 * MIN);

    e.task_delete(&id).unwrap();

    assert!(e.tasks().unwrap().is_empty(), "gone from Today");
    assert_eq!(e.day_stats(now).unwrap(), stats, "today's totals unchanged");
    let after = e.history(&day, now).unwrap();
    assert_eq!(after.days, before.days);
    assert_eq!(after.selected.focus_ms, before.selected.focus_ms);
    assert_eq!(after.selected.pomodoros, before.selected.pomodoros);
    assert_eq!(after.selected.entries.len(), before.selected.entries.len());
    assert!(after
        .selected
        .entries
        .iter()
        .all(|x| x.task_title.is_none()));
    assert!(matches!(
        e.start_focus(now, Some(id)),
        Err(CommandError::NotFound(_))
    ));
}

#[test]
fn the_task_in_the_current_focus_or_question_cannot_be_deleted() {
    let mut e = Engine::open_in_memory(T0).unwrap();
    let id = e.task_create(T0, "Busy", None).unwrap();
    let other = e.task_create(T0, "Other", None).unwrap();
    e.start_focus(T0, Some(id.clone())).unwrap();
    run(&mut e, T0, T0 + 5 * MIN);
    let before = e.snapshot(T0 + 5 * MIN).unwrap();
    assert!(matches!(
        e.task_delete(&id),
        Err(CommandError::NotAllowed(_))
    ));
    assert_eq!(e.snapshot(T0 + 5 * MIN).unwrap(), before, "nothing changed");

    e.pause(T0 + 5 * MIN).unwrap();
    assert!(matches!(
        e.task_delete(&id),
        Err(CommandError::NotAllowed(_))
    ));
    e.resume(T0 + 6 * MIN).unwrap();

    // Asleep for 10 minutes: the keep/discard question is about this task.
    e.tick(T0 + 16 * MIN).unwrap();
    assert_eq!(e.snapshot(T0 + 16 * MIN).unwrap().phase, "gapPending");
    assert!(matches!(
        e.task_delete(&id),
        Err(CommandError::NotAllowed(_))
    ));

    // Another to-do can still go, and the question stays open.
    e.task_delete(&other).unwrap();
    assert_eq!(e.snapshot(T0 + 16 * MIN).unwrap().phase, "gapPending");

    e.resolve_gap(T0 + 16 * MIN, work_time_core::model::GapAnswer::Keep)
        .unwrap();
    run(&mut e, T0 + 16 * MIN, T0 + 27 * MIN);
    let over = e.snapshot(T0 + 27 * MIN).unwrap();
    assert_eq!(over.phase, "focusOver");
    // After the focus is over, deleting is allowed and the Outside cycle is untouched.
    e.task_delete(&id).unwrap();
    let after = e.snapshot(T0 + 27 * MIN).unwrap();
    assert_eq!(after.phase, "focusOver");
    assert_eq!(after.gap_start_ms, over.gap_start_ms);
    assert_eq!(after.today, over.today);
    assert_eq!(after.task_title, None);
    assert_eq!(after.task_id, None);
}

#[test]
fn another_profiles_task_cannot_be_renamed_or_deleted() {
    let a_db = temp_db("profile-a");
    let b_db = temp_db("profile-b");
    let mut a = Engine::open(&a_db, T0).unwrap();
    let mut b = Engine::open(&b_db, T0).unwrap();
    let id = a.task_create(T0, "Ana's plan", None).unwrap();
    assert!(matches!(
        b.task_rename(&id, "Ben's now"),
        Err(CommandError::NotFound(_))
    ));
    assert!(matches!(b.task_delete(&id), Err(CommandError::NotFound(_))));
    let tasks = a.tasks().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].title, "Ana's plan");
    assert!(b.tasks().unwrap().is_empty());
}

#[test]
fn deleting_several_to_dos_is_all_or_nothing_and_queues_only_theirs() {
    let db = temp_db("delete-several");
    let mut e = Engine::open(&db, T0).unwrap();
    let ids: Vec<String> = ["Draft", "Review", "Sketch", "Plan"]
        .iter()
        .enumerate()
        .map(|(i, t)| e.task_create(T0 + i as i64, t, None).unwrap())
        .collect();
    let left =
        |e: &Engine| -> Vec<String> { e.tasks().unwrap().into_iter().map(|t| t.title).collect() };
    e.start_focus(T0 + MIN, Some(ids[1].clone())).unwrap();
    clear_dirty(&db);

    assert!(matches!(
        e.tasks_delete(&[ids[0].clone(), ids[1].clone()]),
        Err(CommandError::NotAllowed(_))
    ));
    assert_eq!(left(&e), ["Draft", "Review", "Sketch", "Plan"]);
    assert!(dirty(&db, &ids[0]).is_empty());

    e.task_delete(&ids[3]).unwrap();
    clear_dirty(&db);
    e.tasks_delete(&[ids[0].clone(), ids[2].clone(), ids[3].clone()])
        .unwrap();
    assert_eq!(left(&e), ["Review"]);
    assert_eq!(dirty(&db, &ids[0]), ["deleted"]);
    assert_eq!(dirty(&db, &ids[2]), ["deleted"]);
    assert!(dirty(&db, &ids[1]).is_empty() && dirty(&db, &ids[3]).is_empty());
    assert!(matches!(
        e.tasks_delete(&[ids[0].clone()]),
        Err(CommandError::NotFound(_))
    ));

    drop(e);
    let e = Engine::open(&db, T0 + 2 * MIN).unwrap();
    assert_eq!(left(&e), ["Review"], "still gone after reopening");
}
