//! The typed boundary every surface calls (TRD §3.2). Payloads here are the exact JSON the
//! renderer sends; each goes through deserialization into the argument struct, then the
//! command function, and the result is checked as the surface sees it: the alerts claimed, the
//! snapshot to draw, and the error a person is shown.
use std::path::PathBuf;

use serde_json::{json, Value};
use work_time_core::commands::*;
use work_time_core::engine::{local_day, Engine};
use work_time_core::model::{Alert, CommandError, Snapshot};
use work_time_core::notify::{alert_message, NotifyPrefs};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn fresh_db(name: &str) -> (PathBuf, Engine) {
    let dir = std::env::temp_dir().join(format!(
        "wt-commands-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("work-time.db");
    let engine = Engine::open(&db, T0).unwrap();
    (db, engine)
}

fn from_json<T: serde::de::DeserializeOwned>(v: Value) -> T {
    serde_json::from_value(v).unwrap()
}

fn run(e: &mut Engine, from: i64, to: i64) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut t = from + SEC;
    while t <= to {
        alerts.extend(tick(e, t).unwrap().alerts);
        t += SEC;
    }
    alerts
}

fn task_id(snap: &Snapshot, title: &str) -> String {
    snap.tasks
        .iter()
        .find(|t| t.title == title)
        .unwrap_or_else(|| panic!("no to-do {title} in {:?}", snap.tasks))
        .id
        .clone()
}

fn error(e: CommandError) -> Value {
    serde_json::to_value(e).unwrap()
}

#[test]
fn a_whole_cycle_runs_through_the_command_boundary_with_the_renderers_payloads() {
    let (_db, mut e) = fresh_db("cycle");
    let created = task_create(
        &mut e,
        T0,
        from_json(json!({ "title": "Write the brief", "estimate": 2 })),
    )
    .unwrap();
    assert!(created.alerts.is_empty());
    let id = task_id(&created.snapshot, "Write the brief");
    assert_eq!(created.snapshot.tasks.len(), 1);
    assert_eq!(created.snapshot.tasks[0].estimate, Some(2));

    let started = start_focus(
        &mut e,
        T0 + SEC,
        from_json(json!({ "taskId": id, "category": "Deep work" })),
    )
    .unwrap();
    assert_eq!(started.snapshot.phase, "focus");
    assert_eq!(started.snapshot.remaining_ms, Some(25 * MIN));
    assert_eq!(
        started.snapshot.session_category.as_deref(),
        Some("Deep work")
    );
    assert_eq!(
        started.snapshot.task_title.as_deref(),
        Some("Write the brief")
    );
    assert_eq!(started.alerts.len(), 1);
    assert!(matches!(started.alerts[0], Alert::FocusStarted { .. }));

    let mut alerts = run(&mut e, T0 + SEC, T0 + 25 * MIN + SEC);
    let done: Vec<_> = alerts
        .drain(..)
        .filter(|a| matches!(a, Alert::FocusDone { .. }))
        .collect();
    assert_eq!(done.len(), 1);
    let msg = alert_message(&done[0]);
    assert_eq!(msg.title, "Focus done");
    assert_eq!(
        msg.body,
        "+1 Pomodoro on Write the brief. Start break when you're ready."
    );

    let over = get_snapshot(&mut e, T0 + 25 * MIN + SEC).unwrap().snapshot;
    assert_eq!(over.phase, "focusOver");
    assert_eq!(over.today.pomodoros, 1);
    assert_eq!(over.today.focus_ms, 25 * MIN);
    assert_eq!(over.task_title.as_deref(), Some("Write the brief"));
    assert!(!over.badge, "the quiet nudge waits five minutes");
    let json_over = serde_json::to_value(&over).unwrap();
    assert_eq!(json_over["phase"], "focusOver");
    assert_eq!(json_over["sessionCategory"], "Deep work");
    assert!(json_over["gapStartMs"].is_i64());

    let quiet = run(&mut e, T0 + 25 * MIN + SEC, T0 + 30 * MIN + SEC);
    assert_eq!(
        quiet
            .iter()
            .filter(|a| matches!(a, Alert::Reminder { .. }))
            .count(),
        1,
        "one quiet reminder, never repeated"
    );
    let badge = get_snapshot(&mut e, T0 + 30 * MIN + SEC).unwrap().snapshot;
    assert!(badge.badge);

    let unknown_gap = set_extra_focus(
        &mut e,
        T0 + 30 * MIN + SEC,
        from_json(json!({ "gapId": "no-such-gap", "minutes": 3 })),
    )
    .unwrap_err();
    assert_eq!(
        error(unknown_gap),
        json!({ "code": "notFound", "message": "That gap no longer exists." })
    );

    let started_break = start_break(&mut e, T0 + 31 * MIN).unwrap();
    assert_eq!(started_break.snapshot.phase, "break");
    assert_eq!(
        started_break.snapshot.break_deadline_ms,
        Some(T0 + 31 * MIN + 5 * MIN)
    );
    let edit = started_break
        .snapshot
        .gap_edit
        .clone()
        .expect("an ended gap can be edited");
    assert_eq!(edit.max_minutes, 5);
    assert_eq!(edit.extra_min, 0);
    assert_eq!(edit.task_title.as_deref(), Some("Write the brief"));
    assert!(matches!(
        started_break.alerts.as_slice(),
        [Alert::BreakStarted { .. }]
    ));

    let edited = set_extra_focus(
        &mut e,
        T0 + 32 * MIN,
        from_json(json!({ "gapId": edit.gap_id, "minutes": 3 })),
    )
    .unwrap();
    assert_eq!(edited.snapshot.gap_edit.unwrap().extra_min, 3);
    assert_eq!(
        edited.snapshot.today.focus_ms,
        28 * MIN,
        "extra focus counts on its gap day"
    );
    let capped = set_extra_focus(
        &mut e,
        T0 + 32 * MIN,
        from_json(json!({ "gapId": edit.gap_id, "minutes": 7 })),
    )
    .unwrap_err();
    assert!(matches!(capped, CommandError::Invalid(_)));

    let to_break_end = run(&mut e, T0 + 31 * MIN, T0 + 36 * MIN + SEC);
    assert_eq!(
        to_break_end
            .iter()
            .filter(|a| matches!(a, Alert::BreakOver { .. }))
            .count(),
        1
    );
    let after = get_snapshot(&mut e, T0 + 37 * MIN).unwrap().snapshot;
    assert_eq!(after.phase, "breakOver");
    assert_eq!(after.tasks[0].pomodoros, 1);
    assert_eq!(after.tasks[0].focus_ms, 25 * MIN + 3 * MIN);
}

#[test]
fn unknown_fields_and_one_sided_work_hours_are_refused_at_the_boundary() {
    assert!(serde_json::from_value::<StartFocusArgs>(json!({
        "taskId": null, "category": null, "sneaky": true
    }))
    .is_err());
    assert!(serde_json::from_value::<WaterLogArgs>(json!({
        "kind": "drank", "extra": 1
    }))
    .is_err());
    assert!(serde_json::from_value::<TaskDoneArgs>(json!({ "taskId": "t" })).is_err());
    let args: WaterHoursArgs = from_json(json!({ "from": 9 * 60, "to": null }));
    assert!(matches!(args.window(), Err(CommandError::Invalid(_))));
    let args: WaterHoursArgs = from_json(json!({ "from": 9 * 60, "to": 17 * 60 }));
    assert_eq!(args.window().unwrap(), Some((540, 1020)));
    let args: WaterHoursArgs = from_json(json!({ "from": null, "to": null }));
    assert_eq!(args.window().unwrap(), None);
    // Old renderers that omit the optional water fields still parse.
    let args: WaterLogArgs = from_json(json!({ "kind": "drank" }));
    assert!(args.nudge_id.is_none() && args.serving_id.is_none() && args.ml.is_none());
}

#[test]
fn water_commands_log_answer_undo_remove_restore_and_save_settings() {
    let (_db, mut e) = fresh_db("water");
    let logged = water_log(
        &mut e,
        T0,
        from_json(json!({ "kind": "drank", "nudgeId": null })),
    )
    .unwrap();
    let w = &logged.snapshot.water;
    assert_eq!((w.drinks_today, w.ml_today, w.unknown_today), (1, 250, 0));
    assert_eq!(w.drinks[0].name.as_deref(), Some("Glass"));
    let drink = w.drinks[0].id.clone();
    assert_eq!(w.last_drink_id.as_deref(), Some(drink.as_str()));

    let typed = water_log(
        &mut e,
        T0 + SEC,
        from_json(json!({ "kind": "drank", "nudgeId": null, "ml": 400, "name": "Tea" })),
    )
    .unwrap();
    let tea = typed.snapshot.water.drinks[0].clone();
    assert_eq!((tea.ml, tea.name.as_deref()), (Some(400), Some("Tea")));
    assert_eq!(typed.snapshot.water.ml_today, 650);

    let undone = water_undo(
        &mut e,
        T0 + 2 * SEC,
        from_json(json!({ "drinkId": tea.id })),
    )
    .unwrap();
    assert_eq!(undone.snapshot.water.drinks.len(), 1);
    assert_eq!(undone.snapshot.water.drinks[0].id, drink);
    let repeated = water_undo(
        &mut e,
        T0 + 3 * SEC,
        from_json(json!({ "drinkId": tea.id })),
    )
    .unwrap();
    assert_eq!(
        repeated.snapshot.water.drinks.len(),
        1,
        "answering the same Undo twice changes nothing"
    );

    let removed =
        water_remove(&mut e, T0 + 4 * SEC, from_json(json!({ "drinkId": drink }))).unwrap();
    assert_eq!(removed.snapshot.water.drinks_today, 0);
    let restored =
        water_restore(&mut e, T0 + 5 * SEC, from_json(json!({ "drinkId": drink }))).unwrap();
    let back = &restored.snapshot.water.drinks;
    assert_eq!(back.len(), 1);
    assert_eq!(
        (back[0].ml, back[0].name.as_deref()),
        (Some(250), Some("Glass"))
    );
    assert_ne!(
        back[0].id, drink,
        "the restored drink returns under a new id"
    );

    let servings = water_servings(
        &mut e,
        T0 + 6 * SEC,
        from_json(json!({
            "servings": [
                { "id": "cup", "name": "Cup", "ml": 200 },
                { "id": "bottle", "name": "Bottle", "ml": 600 }
            ],
            "defaultId": "bottle"
        })),
    )
    .unwrap();
    assert_eq!(servings.snapshot.water.default_serving_id, "bottle");
    assert_eq!(servings.snapshot.water.servings.len(), 2);
    let bad = water_servings(
        &mut e,
        T0 + 6 * SEC,
        from_json(json!({
            "servings": [{ "id": "cup", "name": "Cup", "ml": 200 }],
            "defaultId": "nope"
        })),
    )
    .unwrap_err();
    assert!(matches!(bad, CommandError::Invalid(_)));

    let target = water_target(
        &mut e,
        T0 + 7 * SEC,
        from_json(json!({ "drinks": 4, "ml": null })),
    )
    .unwrap();
    assert_eq!(target.snapshot.water.target, Some(4));
    let both = water_target(
        &mut e,
        T0 + 7 * SEC,
        from_json(json!({ "drinks": 4, "ml": 1000 })),
    )
    .unwrap_err();
    assert!(matches!(both, CommandError::Invalid(_)));

    let hours = water_hours(
        &mut e,
        T0 + 8 * SEC,
        from_json(json!({ "from": 9 * 60, "to": 17 * 60 })),
    )
    .unwrap();
    assert_eq!(
        (
            hours.snapshot.water.hours_from,
            hours.snapshot.water.hours_to
        ),
        (Some(540), Some(1020))
    );
    let reversed = water_hours(
        &mut e,
        T0 + 8 * SEC,
        from_json(json!({ "from": 17 * 60, "to": 9 * 60 })),
    )
    .unwrap_err();
    assert!(matches!(reversed, CommandError::Invalid(_)));

    let settings = water_settings(
        &mut e,
        T0 + 9 * SEC,
        from_json(json!({
            "enabled": true, "intervalMin": 90, "target": null, "timedMin": 30
        })),
    )
    .unwrap();
    let w = &settings.snapshot.water;
    assert_eq!((w.interval_min, w.timed_min), (90, Some(30)));
    assert!(w.next_reminder_at.is_some());
    let bad_setting = water_settings(
        &mut e,
        T0 + 9 * SEC,
        from_json(json!({ "enabled": true, "intervalMin": 45, "target": null, "timedMin": null })),
    )
    .unwrap_err();
    assert!(matches!(bad_setting, CommandError::Invalid(_)));
}

#[test]
fn task_commands_cover_rename_done_delete_archive_and_restore_with_typed_errors() {
    let (_db, mut e) = fresh_db("tasks");
    task_create(
        &mut e,
        T0,
        from_json(json!({ "title": "  First  ", "estimate": 1 })),
    )
    .unwrap();
    // Yesterday's to-do: Start fresh only offers to-dos from before today's local midnight.
    task_create(
        &mut e,
        T0 - 24 * 60 * MIN,
        from_json(json!({ "title": "Second", "estimate": null })),
    )
    .unwrap();
    let snap = get_snapshot(&mut e, T0 + 2 * SEC).unwrap().snapshot;
    let first = task_id(&snap, "First");
    let second = task_id(&snap, "Second");
    let bad = task_create(
        &mut e,
        T0,
        from_json(json!({ "title": "   ", "estimate": null })),
    )
    .unwrap_err();
    assert!(matches!(bad, CommandError::Invalid(_)));
    let bad_est = task_create(
        &mut e,
        T0,
        from_json(json!({ "title": "X", "estimate": 5 })),
    )
    .unwrap_err();
    assert!(matches!(bad_est, CommandError::Invalid(_)));

    let renamed = task_rename(
        &mut e,
        T0 + 3 * SEC,
        from_json(json!({ "taskId": first, "title": "First, clarified" })),
    )
    .unwrap();
    assert!(renamed
        .snapshot
        .tasks
        .iter()
        .any(|t| t.title == "First, clarified"));

    let done = task_set_done(
        &mut e,
        T0 + 4 * SEC,
        from_json(json!({ "taskId": second, "done": true })),
    )
    .unwrap();
    let second_view = done.snapshot.tasks.iter().find(|t| t.id == second).unwrap();
    assert_eq!(second_view.done_at, Some(T0 + 4 * SEC));

    let started = start_focus(
        &mut e,
        T0 + 5 * SEC,
        from_json(json!({ "taskId": first, "category": null })),
    )
    .unwrap();
    let session = started.snapshot.session_id.clone().unwrap();
    let in_use =
        task_delete(&mut e, T0 + 6 * SEC, from_json(json!({ "taskId": first }))).unwrap_err();
    assert_eq!(
        error(in_use),
        json!({
            "code": "notAllowed",
            "message": "This to-do is in the current focus. Finish it or switch to-dos before deleting."
        })
    );
    let linked = link_session(
        &mut e,
        T0 + 7 * SEC,
        from_json(json!({ "sessionId": session, "taskId": null })),
    )
    .unwrap_err();
    assert!(
        matches!(linked, CommandError::NotAllowed(_)),
        "a running focus names its to-do from Today"
    );
    let cat = set_session_category(
        &mut e,
        T0 + 8 * SEC,
        from_json(json!({ "sessionId": session, "category": "Admin" })),
    )
    .unwrap();
    assert_eq!(cat.snapshot.session_category.as_deref(), Some("Admin"));
    let finished = finish(&mut e, T0 + 9 * SEC).unwrap();
    assert_eq!(finished.snapshot.phase, "idle");
    assert_eq!(finished.snapshot.today.partial_ms, 4 * SEC);

    let relinked = link_session(
        &mut e,
        T0 + 10 * SEC,
        from_json(json!({ "sessionId": session, "taskId": second })),
    )
    .unwrap();
    let second_view = relinked
        .snapshot
        .tasks
        .iter()
        .find(|t| t.id == second)
        .unwrap();
    assert_eq!(second_view.partial_ms, 4 * SEC);
    assert_eq!(second_view.id, second);

    let deleted =
        task_delete(&mut e, T0 + 11 * SEC, from_json(json!({ "taskId": first }))).unwrap();
    assert!(!deleted.snapshot.tasks.iter().any(|t| t.id == first));
    let missing = task_rename(
        &mut e,
        T0 + 12 * SEC,
        from_json(json!({ "taskId": first, "title": "Again" })),
    )
    .unwrap_err();
    assert_eq!(
        error(missing),
        json!({ "code": "notFound", "message": "That to-do no longer exists." })
    );

    // Archive and restore (NAU-353): a to-do from before today with no focus time today moves
    // to the archive and comes back; today's work is left in Today.
    task_create(
        &mut e,
        T0 - 48 * 60 * MIN,
        from_json(json!({ "title": "Old idea", "estimate": null })),
    )
    .unwrap();
    let snap = get_snapshot(&mut e, T0 + 12 * SEC).unwrap().snapshot;
    let old = task_id(&snap, "Old idea");
    assert_eq!(snap.older_task_ids, vec![old.clone()]);
    let archived = tasks_archive(
        &mut e,
        T0 + 13 * SEC,
        from_json(json!({ "taskIds": [old, second] })),
    )
    .unwrap();
    assert!(!archived.snapshot.tasks.iter().any(|t| t.id == old));
    assert!(
        archived.snapshot.tasks.iter().any(|t| t.id == second),
        "today's work stays"
    );
    assert_eq!(archived.snapshot.archived.len(), 1);
    assert_eq!(archived.snapshot.archived[0].id, old);
    let restored = tasks_restore(
        &mut e,
        T0 + 14 * SEC,
        from_json(json!({ "taskIds": [old] })),
    )
    .unwrap();
    assert!(restored.snapshot.tasks.iter().any(|t| t.id == old));
    assert!(restored.snapshot.archived.is_empty());
    let again = tasks_restore(
        &mut e,
        T0 + 15 * SEC,
        from_json(json!({ "taskIds": [old] })),
    )
    .unwrap_err();
    assert_eq!(
        error(again),
        json!({ "code": "notFound", "message": "That to-do isn't archived anymore." })
    );
}

#[test]
fn pause_resume_quit_and_gap_answers_go_through_the_boundary() {
    let (_db, mut e) = fresh_db("phases");
    let focus = start_focus(
        &mut e,
        T0,
        from_json(json!({ "taskId": null, "category": null })),
    )
    .unwrap();
    assert!(focus.snapshot.session_id.is_some());

    run(&mut e, T0, T0 + 5 * MIN);
    let paused = pause(&mut e, T0 + 5 * MIN).unwrap();
    assert!(paused.snapshot.paused);
    assert_eq!(paused.snapshot.remaining_ms, Some(20 * MIN));
    let resumed = resume(&mut e, T0 + 6 * MIN).unwrap();
    assert!(!resumed.snapshot.paused);
    assert_eq!(
        resumed.snapshot.remaining_ms,
        Some(20 * MIN),
        "the pause doesn't eat focus time"
    );

    // Quitting during a focus ends it as partial, unless 0:00 already passed.
    let quit_early = confirm_quit(&mut e, T0 + 7 * MIN).unwrap();
    assert_eq!(quit_early.snapshot.phase, "idle");
    assert_eq!(quit_early.snapshot.today.partial_ms, 6 * MIN);

    // An interruption longer than a minute freezes for keep/discard after the next tick.
    let again = T0 + 10 * MIN;
    start_focus(
        &mut e,
        again,
        from_json(json!({ "taskId": null, "category": null })),
    )
    .unwrap();
    run(&mut e, again, again + 2 * MIN);
    let away = again + 2 * MIN + 70 * SEC;
    let gap_tick = tick(&mut e, away).unwrap();
    assert_eq!(gap_tick.snapshot.phase, "gapPending");
    assert_eq!(gap_tick.snapshot.away_ms, Some(70 * SEC));
    assert_eq!(gap_tick.snapshot.remaining_ms, Some(23 * MIN));
    let discard = resolve_gap(
        &mut e,
        away + 80 * SEC,
        from_json(json!({ "answer": "discard" })),
    )
    .unwrap();
    assert_eq!(discard.snapshot.phase, "focus");
    assert_eq!(discard.snapshot.remaining_ms, Some(23 * MIN));

    run(&mut e, away + 80 * SEC, away + 90 * SEC);
    let finished = finish(&mut e, away + 90 * SEC).unwrap();
    assert_eq!(finished.snapshot.phase, "idle");
}

#[test]
fn history_export_scenery_and_notifications_commands_return_what_the_surfaces_read() {
    let (_db, mut e) = fresh_db("reads");
    let started = start_focus(
        &mut e,
        T0,
        from_json(json!({ "taskId": null, "category": "Deep work" })),
    )
    .unwrap();
    assert!(started.snapshot.session_id.is_some());
    run(&mut e, T0, T0 + 25 * MIN + SEC);
    let day = local_day(T0 + 25 * MIN + SEC);
    let week = history_query(&e, T0 + 26 * MIN, from_json(json!({ "day": day }))).unwrap();
    let json_week = serde_json::to_value(&week).unwrap();
    assert_eq!(json_week["weekStart"], day_of_monday(&day));
    assert_eq!(json_week["today"], day);
    assert_eq!(json_week["selected"]["day"], day);
    assert_eq!(json_week["selected"]["pomodoros"], 1);
    assert_eq!(json_week["selected"]["focusMs"], 25 * MIN);
    assert_eq!(json_week["selected"]["entries"][0]["kind"], "focus");
    assert_eq!(json_week["selected"]["entries"][0]["category"], "Deep work");
    assert_eq!(json_week["selected"]["entries"][0]["outcome"], "completed");
    assert_eq!(json_week["days"][0].as_object().unwrap().len(), 2);
    let bad_day = history_query(&e, T0, from_json(json!({ "day": "14-12-2026" }))).unwrap_err();
    assert!(matches!(bad_day, CommandError::Invalid(_)));

    let csv = export_data(&e, T0 + 26 * MIN, from_json(json!({ "format": "csv" }))).unwrap();
    assert_eq!(csv.file_name, format!("work-time-{day}.csv"));
    let text = String::from_utf8(csv.bytes).unwrap();
    assert!(text.starts_with('\u{feff}'));
    assert!(text.contains(
        "date,type,start,end,minutes,outcome,pomodoro,task,category,extra_minutes,device\r\n"
    ));
    assert_eq!(text.lines().count(), 2, "header and one focus row");
    let json_export =
        export_data(&e, T0 + 26 * MIN, from_json(json!({ "format": "json" }))).unwrap();
    assert_eq!(json_export.file_name, format!("work-time-{day}.json"));
    let doc: Value = serde_json::from_slice(&json_export.bytes).unwrap();
    assert_eq!(doc["format"], "work-time-export");
    assert_eq!(doc["version"], 1);
    assert_eq!(doc["sessions"][0]["outcome"], "completed");
    assert_eq!(doc["days"][0]["pomodoros"], 1);
    assert!(doc.get("tokens").is_none());
    let bad_format = serde_json::from_value::<ExportArgs>(json!({ "format": "xml" }));
    assert!(bad_format.is_err());

    let scenery = set_scenery(
        &mut e,
        T0 + 27 * MIN,
        from_json(json!({ "scenery": "pines" })),
    )
    .unwrap();
    assert_eq!(scenery.snapshot.scenery, "pines");
    let unknown = set_scenery(
        &mut e,
        T0 + 27 * MIN,
        from_json(json!({ "scenery": "desert" })),
    )
    .unwrap_err();
    assert!(matches!(unknown, CommandError::Invalid(_)));
    assert_eq!(
        get_snapshot(&mut e, T0 + 27 * MIN)
            .unwrap()
            .snapshot
            .scenery,
        "pines"
    );

    let dir = std::env::temp_dir().join(format!("wt-commands-notify-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prefs = NotifyPrefs::load(&dir);
    assert!(prefs.enabled());
    notifications_set(&prefs, from_json(json!({ "enabled": false }))).unwrap();
    assert!(
        !NotifyPrefs::load(&dir).enabled(),
        "saved for the next launch"
    );
    notifications_set(&prefs, from_json(json!({ "enabled": true }))).unwrap();
    assert!(NotifyPrefs::load(&dir).enabled());
    let _ = std::fs::remove_dir_all(&dir);
}

fn day_of_monday(day: &str) -> String {
    use chrono::Datelike;
    let d = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
    let monday = d
        .checked_sub_days(chrono::Days::new(u64::from(
            d.weekday().num_days_from_monday(),
        )))
        .unwrap();
    monday.format("%Y-%m-%d").to_string()
}
