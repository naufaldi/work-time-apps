//! Start fresh (NAU-353): to-dos from before today stay in Today until the person chooses to
//! archive them. Archiving keeps effort and History, protects today's work and the current
//! session, survives a restart, syncs as one field, and can be undone with restore.
use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::Connection;
use work_time_core::engine::Engine;
use work_time_core::model::{CommandError, GapAnswer};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
const STEP: i64 = 10_000;

/// Local wall time on 2026-12-<d>, as epoch ms.
fn at(d: u32, h: u32, m: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(2026, 12, d)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + STEP;
    while t < to {
        e.tick(t).unwrap();
        t += STEP;
    }
    e.tick(to).unwrap();
}

fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("wt-fresh-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("work-time.db")
}

fn ids(e: &Engine, now: i64) -> Vec<String> {
    let mut v: Vec<String> = e
        .snapshot(now)
        .unwrap()
        .tasks
        .into_iter()
        .map(|t| t.id)
        .collect();
    v.sort();
    v
}

fn archived(e: &Engine, now: i64) -> Vec<String> {
    let mut v: Vec<String> = e
        .snapshot(now)
        .unwrap()
        .archived
        .into_iter()
        .map(|t| t.id)
        .collect();
    v.sort();
    v
}

fn older(e: &Engine, now: i64) -> Vec<String> {
    let mut v = e.snapshot(now).unwrap().older_task_ids;
    v.sort();
    v
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

#[test]
fn snapshot_and_standalone_lists_keep_their_order_when_timestamps_tie() {
    let now = at(16, 9, 0);
    let path = temp_db("list-order");
    let e = Engine::open(&path, now).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO tasks (id, title, created_at, done_at, archived_at) VALUES
             ('c', 'Later', 30, NULL, NULL),
             ('b', 'Second', 20, NULL, NULL),
             ('a', 'First', 20, NULL, NULL),
             ('f', 'Done second', 1, 10, NULL),
             ('e', 'Done first', 2, 10, NULL),
             ('d', 'Done later', 3, 15, NULL),
             ('g', 'Older archive', 1, NULL, 40),
             ('h', 'Created later', 3, NULL, 50),
             ('j', 'Created second', 2, NULL, 50),
             ('i', 'Created first', 2, 4, 50),
             ('k', 'Deleted', 1, NULL, NULL);
             UPDATE tasks SET deleted = 1 WHERE id = 'k';",
        )
        .unwrap();
    let snap = e.snapshot(now).unwrap();
    for list in [snap.tasks, e.tasks().unwrap()] {
        let ids: Vec<_> = list.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c", "e", "f", "d"]);
    }
    for list in [snap.archived, e.archived_tasks().unwrap()] {
        let ids: Vec<_> = list.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["i", "j", "h", "g"]);
    }
}

#[test]
fn yesterdays_to_dos_are_offered_on_the_next_day_and_never_archived_on_their_own() {
    let mut e = Engine::open_in_memory(at(15, 9, 0)).unwrap();
    let open = e
        .task_create(at(15, 9, 0), "Draft the Q1 handover notes", Some(2))
        .unwrap();
    let done = e
        .task_create(at(15, 9, 5), "Review PR feedback", None)
        .unwrap();
    e.task_set_done(at(15, 17, 0), &done, true).unwrap();

    assert!(
        older(&e, at(15, 23, 59)).is_empty(),
        "nothing is older on its own day"
    );

    run(&mut e, at(15, 23, 50), at(16, 0, 10));
    let next = e.snapshot(at(16, 9, 0)).unwrap();
    assert_eq!(
        ids(&e, at(16, 9, 0)),
        sorted(vec![open.clone(), done.clone()])
    );
    assert_eq!(older(&e, at(16, 9, 0)), sorted(vec![open, done]));
    assert!(next.archived.is_empty(), "rollover archives nothing");
}

#[test]
fn start_fresh_archives_only_older_to_dos_and_keeps_todays_work() {
    let mut e = Engine::open_in_memory(at(15, 9, 0)).unwrap();
    let old = e.task_create(at(15, 9, 0), "Old open", None).unwrap();
    let old_done = e.task_create(at(15, 9, 1), "Old done", None).unwrap();
    e.task_set_done(at(15, 18, 0), &old_done, true).unwrap();
    let worked = e
        .task_create(at(15, 9, 2), "Worked on today", None)
        .unwrap();
    let done_today = e.task_create(at(15, 9, 3), "Done today", None).unwrap();

    e.start_focus(at(16, 9, 0), Some(worked.clone())).unwrap();
    run(&mut e, at(16, 9, 0), at(16, 9, 10));
    e.finish(at(16, 9, 10)).unwrap();
    e.task_set_done(at(16, 9, 20), &done_today, true).unwrap();
    let fresh = e.task_create(at(16, 9, 30), "Made today", None).unwrap();

    let now = at(16, 10, 0);
    assert_eq!(older(&e, now), sorted(vec![old.clone(), old_done.clone()]));

    // A stale request naming today's to-dos too archives only what is still older.
    let all = vec![
        old.clone(),
        old_done.clone(),
        worked.clone(),
        done_today.clone(),
        fresh.clone(),
    ];
    let moved = e.tasks_archive(now, &all).unwrap();
    assert_eq!(sorted(moved), sorted(vec![old.clone(), old_done.clone()]));

    assert_eq!(ids(&e, now), sorted(vec![worked, done_today, fresh]));
    assert_eq!(archived(&e, now), sorted(vec![old, old_done]));
    assert!(
        older(&e, now).is_empty(),
        "the offer goes away once nothing older is left"
    );
}

#[test]
fn the_to_do_of_a_running_paused_away_or_finished_focus_is_never_archived() {
    // Running focus that started on an old to-do this morning: its open segment isn't saved yet.
    let mut e = Engine::open_in_memory(at(15, 9, 0)).unwrap();
    let running = e.task_create(at(15, 9, 0), "Running", None).unwrap();
    let other = e.task_create(at(15, 9, 1), "Other", None).unwrap();
    e.start_focus(at(16, 0, 5), Some(running.clone())).unwrap();
    run(&mut e, at(16, 0, 5), at(16, 0, 6));
    let before = e.snapshot(at(16, 0, 6)).unwrap();
    assert_eq!(older(&e, at(16, 0, 6)), vec![other.clone()]);
    let moved = e
        .tasks_archive(at(16, 0, 6), &[running.clone(), other.clone()])
        .unwrap();
    assert_eq!(moved, vec![other]);
    let after = e.snapshot(at(16, 0, 6)).unwrap();
    assert_eq!(
        (
            after.phase,
            after.task_id.clone(),
            after.remaining_ms,
            after.session_id.clone()
        ),
        (
            before.phase,
            before.task_id.clone(),
            before.remaining_ms,
            before.session_id.clone()
        ),
        "the timer is untouched"
    );
    assert_eq!(
        after.tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![running.clone()]
    );

    // Paused.
    e.pause(at(16, 0, 6)).unwrap();
    assert!(e
        .tasks_archive(at(16, 0, 7), std::slice::from_ref(&running))
        .unwrap()
        .is_empty());

    // Away: keep/discard question pending.
    let mut g = Engine::open_in_memory(at(15, 9, 0)).unwrap();
    let away = g.task_create(at(15, 9, 0), "Away", None).unwrap();
    g.start_focus(at(15, 23, 50), Some(away.clone())).unwrap();
    run(&mut g, at(15, 23, 50), at(15, 23, 55));
    g.tick(at(16, 0, 30)).unwrap();
    assert_eq!(g.snapshot(at(16, 0, 30)).unwrap().phase, "gapPending");
    assert!(g
        .tasks_archive(at(16, 0, 30), std::slice::from_ref(&away))
        .unwrap()
        .is_empty());
    g.resolve_gap(at(16, 0, 31), GapAnswer::Discard).unwrap();

    // Focus done last night and still showing next morning (the stale card in the issue).
    let mut f = Engine::open_in_memory(at(15, 21, 0)).unwrap();
    let late = f.task_create(at(15, 21, 0), "Late focus", None).unwrap();
    f.start_focus(at(15, 21, 45), Some(late.clone())).unwrap();
    run(&mut f, at(15, 21, 45), at(15, 22, 10) + SEC);
    run(&mut f, at(15, 22, 10) + SEC, at(15, 23, 59));
    run(&mut f, at(15, 23, 59), at(16, 9, 0));
    let over = f.snapshot(at(16, 9, 0)).unwrap();
    assert_eq!(over.phase, "focusOver");
    assert!(f
        .tasks_archive(at(16, 9, 0), std::slice::from_ref(&late))
        .unwrap()
        .is_empty());
    assert!(older(&f, at(16, 9, 0)).is_empty());
    let still = f.snapshot(at(16, 9, 0)).unwrap();
    assert_eq!(
        (still.phase, still.gap_start_ms),
        (over.phase, over.gap_start_ms)
    );
}

#[test]
fn archived_to_dos_keep_their_effort_and_history() {
    let mut e = Engine::open_in_memory(at(15, 9, 0)).unwrap();
    let spec = e
        .task_create(at(15, 9, 0), "Write the spec", Some(2))
        .unwrap();
    e.start_focus(at(15, 10, 0), Some(spec.clone())).unwrap();
    run(&mut e, at(15, 10, 0), at(15, 10, 25) + SEC);
    e.start_break(at(15, 10, 26)).unwrap();
    run(&mut e, at(15, 10, 26), at(15, 10, 32));
    e.start_focus(at(15, 11, 0), Some(spec.clone())).unwrap();
    run(&mut e, at(15, 11, 0), at(15, 11, 7));
    e.finish(at(15, 11, 7)).unwrap();

    let now = at(16, 9, 0);
    let history_before = serde_json::to_value(e.history("2026-12-15", now).unwrap()).unwrap();
    e.tasks_archive(now, std::slice::from_ref(&spec)).unwrap();

    let snap = e.snapshot(now).unwrap();
    assert!(snap.tasks.is_empty());
    let kept = &snap.archived[0];
    assert_eq!(kept.id, spec);
    assert_eq!(kept.title, "Write the spec");
    assert_eq!(
        (kept.pomodoros, kept.focus_ms, kept.partial_ms),
        (1, 32 * MIN, 7 * MIN)
    );
    let history_after = serde_json::to_value(e.history("2026-12-15", now).unwrap()).unwrap();
    assert_eq!(history_after, history_before, "History reads the same");
    let titles: Vec<&str> = history_after["selected"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["taskTitle"].as_str())
        .collect();
    assert_eq!(titles, vec!["Write the spec", "Write the spec"]);
}

#[test]
fn each_archived_to_do_says_when_it_was_archived_so_the_archive_can_group_by_day() {
    let mut e = Engine::open_in_memory(at(14, 9, 0)).unwrap();
    let monday = e.task_create(at(14, 9, 0), "Monday's draft", None).unwrap();
    let tuesday = e
        .task_create(at(15, 9, 0), "Tuesday's notes", None)
        .unwrap();
    let today = e.task_create(at(17, 8, 0), "Today's plan", None).unwrap();
    e.tasks_archive(at(16, 9, 0), std::slice::from_ref(&monday))
        .unwrap();
    e.tasks_archive(at(17, 8, 30), std::slice::from_ref(&tuesday))
        .unwrap();

    let snap = e.snapshot(at(17, 8, 31)).unwrap();
    let when: Vec<(&str, Option<i64>)> = snap
        .archived
        .iter()
        .map(|t| (t.id.as_str(), t.archived_at))
        .collect();
    assert_eq!(
        when,
        vec![
            (tuesday.as_str(), Some(at(17, 8, 30))),
            (monday.as_str(), Some(at(16, 9, 0))),
        ],
        "newest archive first, each with its own archive time"
    );
    let listed: Vec<(&str, Option<i64>)> = snap
        .tasks
        .iter()
        .map(|t| (t.id.as_str(), t.archived_at))
        .collect();
    assert_eq!(listed, vec![(today.as_str(), None)]);

    e.tasks_restore(std::slice::from_ref(&monday)).unwrap();
    let back = e.snapshot(at(17, 8, 32)).unwrap();
    let restored = back.tasks.iter().find(|t| t.id == monday).unwrap();
    assert_eq!(
        restored.archived_at, None,
        "restored to-dos are no longer dated as archived"
    );
}

#[test]
fn archive_survives_a_restart_and_restore_brings_to_dos_back_with_their_effort() {
    let db = temp_db("restart");
    let mut e = Engine::open(&db, at(15, 9, 0)).unwrap();
    let a = e.task_create(at(15, 9, 0), "Alpha", None).unwrap();
    let b = e.task_create(at(15, 9, 1), "Beta", None).unwrap();
    e.start_focus(at(15, 10, 0), Some(a.clone())).unwrap();
    run(&mut e, at(15, 10, 0), at(15, 10, 25) + SEC);
    e.start_break(at(15, 10, 26)).unwrap();
    run(&mut e, at(15, 10, 26), at(15, 10, 32));
    e.task_set_done(at(15, 12, 0), &b, true).unwrap();
    let effort = e.tasks().unwrap().into_iter().find(|t| t.id == a).unwrap();
    e.tasks_archive(at(16, 9, 0), &[a.clone(), b.clone()])
        .unwrap();
    drop(e);

    let mut e = Engine::open(&db, at(16, 9, 5)).unwrap();
    assert!(
        ids(&e, at(16, 9, 5)).is_empty(),
        "still archived after reopening"
    );
    assert_eq!(
        archived(&e, at(16, 9, 5)),
        sorted(vec![a.clone(), b.clone()])
    );

    e.tasks_restore(std::slice::from_ref(&a)).unwrap();
    let snap = e.snapshot(at(16, 9, 6)).unwrap();
    let back = snap.tasks.iter().find(|t| t.id == a).unwrap();
    assert_eq!(back, &effort, "same title, estimate, done state and effort");
    assert_eq!(archived(&e, at(16, 9, 6)), vec![b.clone()]);
    assert_eq!(
        older(&e, at(16, 9, 6)),
        vec![a.clone()],
        "it is offered again"
    );

    e.tasks_restore(std::slice::from_ref(&b)).unwrap();
    let b_row = e.tasks().unwrap().into_iter().find(|t| t.id == b).unwrap();
    assert_eq!(
        b_row.done_at,
        Some(at(15, 12, 0)),
        "a done to-do comes back done"
    );
    assert!(matches!(
        e.tasks_restore(&[b]),
        Err(CommandError::NotFound(_))
    ));

    let c = Connection::open(&db).unwrap();
    let rows: (i64, i64) = c
        .query_row("SELECT COUNT(*), SUM(deleted) FROM tasks", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(rows, (2, 0), "nothing was deleted");
}

#[test]
fn archive_and_restore_queue_one_sync_field_and_a_new_to_do_queues_none() {
    let db = temp_db("dirty");
    let mut e = Engine::open(&db, at(15, 9, 0)).unwrap();
    let a = e.task_create(at(15, 9, 0), "Alpha", None).unwrap();
    let fields = |id: &str| -> Vec<String> {
        let c = Connection::open(&db).unwrap();
        let mut st = c
            .prepare("SELECT field FROM sync_dirty WHERE kind = 'task' AND record_id = ?1 ORDER BY field")
            .unwrap();
        st.query_map([id], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert!(!fields(&a).contains(&"archived_at".to_string()));
    Connection::open(&db)
        .unwrap()
        .execute("DELETE FROM sync_dirty", [])
        .unwrap();
    e.tasks_archive(at(16, 9, 0), std::slice::from_ref(&a))
        .unwrap();
    assert_eq!(fields(&a), vec!["archived_at"]);
    Connection::open(&db)
        .unwrap()
        .execute("DELETE FROM sync_dirty", [])
        .unwrap();
    e.tasks_restore(std::slice::from_ref(&a)).unwrap();
    assert_eq!(fields(&a), vec!["archived_at"]);
}

#[test]
fn an_archived_to_do_cannot_start_or_take_over_a_focus_from_a_stale_list() {
    let mut e = Engine::open_in_memory(at(15, 9, 0)).unwrap();
    let old = e.task_create(at(15, 9, 0), "Older plan", None).unwrap();
    e.tasks_archive(at(16, 9, 0), std::slice::from_ref(&old))
        .unwrap();

    // A Scene or Today row rendered before the archive still sends its id.
    assert!(matches!(
        e.start_focus(at(16, 9, 1), Some(old.clone())),
        Err(CommandError::NotAllowed(_))
    ));
    let idle = e.snapshot(at(16, 9, 1)).unwrap();
    assert_eq!(
        (idle.phase, idle.task_id),
        ("idle", None),
        "no focus started"
    );

    // An untitled run can't be named after it either.
    e.start_focus(at(16, 9, 2), None).unwrap();
    run(&mut e, at(16, 9, 2), at(16, 9, 5));
    assert!(matches!(
        e.start_focus(at(16, 9, 5), Some(old.clone())),
        Err(CommandError::NotAllowed(_))
    ));
    assert!(matches!(
        e.link_run(at(16, 9, 5), old.clone()),
        Err(CommandError::NotAllowed(_))
    ));
    let still = e.snapshot(at(16, 9, 5)).unwrap();
    assert_eq!((still.phase, still.task_id), ("focus", None));

    e.tasks_restore(std::slice::from_ref(&old)).unwrap();
    e.start_focus(at(16, 9, 6), Some(old.clone())).unwrap();
    assert_eq!(e.snapshot(at(16, 9, 6)).unwrap().task_id, Some(old));
}

#[test]
fn finished_focus_uses_the_last_segment_even_when_it_has_no_task() {
    let db = temp_db("finished");
    let start = at(15, 21, 0);
    let mut e = Engine::open(&db, start).unwrap();
    let task = e.task_create(start, "Late plan", None).unwrap();
    e.start_focus(start, Some(task.clone())).unwrap();
    run(&mut e, start, start + 25 * MIN + SEC);
    drop(e);

    let conn = Connection::open(&db).unwrap();
    conn.execute("UPDATE tasks SET archived_at = ?1", [at(15, 22, 0)])
        .unwrap();
    let now = at(16, 9, 0);
    let e = Engine::open(&db, now).unwrap();
    let kept = e.snapshot(now).unwrap();
    assert_eq!(kept.phase, "focusOver");
    assert_eq!(kept.task_id.as_ref(), Some(&task));
    assert_eq!(kept.tasks[0].id, task);
    assert!(kept.archived.is_empty() && kept.older_task_ids.is_empty());

    conn.execute(
        "INSERT INTO segments (session_id, task_id, start, end)
         SELECT session_id, NULL, end, end FROM segments",
        [],
    )
    .unwrap();
    let untitled = e.snapshot(now).unwrap();
    assert_eq!(untitled.task_id, None);
    assert!(untitled.tasks.is_empty() && untitled.older_task_ids.is_empty());
    assert_eq!(untitled.archived[0].id, task);
}

#[test]
fn a_running_to_do_archived_on_another_computer_stays_in_today_until_its_session_ends() {
    let db = temp_db("incoming");
    let mut e = Engine::open(&db, at(15, 9, 0)).unwrap();
    let old = e.task_create(at(15, 9, 0), "Older plan", None).unwrap();
    e.start_focus(at(16, 9, 0), Some(old.clone())).unwrap();
    run(&mut e, at(16, 9, 0), at(16, 9, 5));

    // The other computer's archive lands the way sync applies it: a plain field write.
    Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE tasks SET archived_at = ?2 WHERE id = ?1",
            rusqlite::params![old, at(16, 9, 4)],
        )
        .unwrap();

    let snap = e.snapshot(at(16, 9, 5)).unwrap();
    assert_eq!(snap.phase, "focus");
    assert_eq!(snap.task_id.as_deref(), Some(old.as_str()));
    assert_eq!(
        snap.tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
        vec![old.clone()],
        "the running to-do keeps its row and controls"
    );
    assert!(snap.archived.is_empty(), "not listed twice");
    e.pause(at(16, 9, 6)).unwrap();
    assert_eq!(
        e.snapshot(at(16, 9, 6)).unwrap().tasks.len(),
        1,
        "paused too"
    );
    e.resume(at(16, 9, 7)).unwrap();
    run(&mut e, at(16, 9, 7), at(16, 9, 8));
    assert!(
        e.start_focus(at(16, 9, 8), Some(old.clone())).is_ok(),
        "pressing its own play is harmless"
    );

    run(&mut e, at(16, 9, 8), at(16, 9, 10));
    e.finish(at(16, 9, 10)).unwrap();
    let after = e.snapshot(at(16, 9, 11)).unwrap();
    assert!(
        after.tasks.is_empty(),
        "the synced archive holds once the session is over"
    );
    assert_eq!(after.archived.len(), 1);
    let synced: Option<i64> = Connection::open(&db)
        .unwrap()
        .query_row("SELECT archived_at FROM tasks WHERE id = ?1", [&old], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        synced,
        Some(at(16, 9, 4)),
        "the synced value is never overwritten"
    );
}
