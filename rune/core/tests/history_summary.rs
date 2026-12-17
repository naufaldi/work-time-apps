//! History selected-day summary (NAU-338): completed 25-minute Pomodoros, distinct tasks
//! completed that day, and water drinks logged that day, read through the `history_query`
//! JSON boundary the renderer consumes. Dated totals and timeline stay untouched.
use chrono::{Local, NaiveDate, TimeZone};
use serde_json::{json, Value};
use work_time_core::engine::Engine;
use work_time_core::water::{WaterKind, WaterSettings};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
const STEP: i64 = 10_000;

/// Local wall time on 2026-12-<d>, as epoch ms.
fn at(d: u32, h: u32, m: u32, s: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(2026, 12, d)
        .unwrap()
        .and_hms_opt(h, m, s)
        .unwrap();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

/// Ticks like the scheduler (well under the 60 s gap threshold), from `from` to `to`.
fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + STEP;
    while t < to {
        e.tick(t).unwrap();
        t += STEP;
    }
    e.tick(to).unwrap();
}

fn fresh(now: i64) -> Engine {
    Engine::open_in_memory(now).unwrap()
}

/// Completed 25-min focus starting at `start`.
fn full_focus(e: &mut Engine, start: i64, task: Option<String>) {
    e.start_focus(start, task).unwrap();
    run(e, start, start + 25 * MIN + SEC);
}

/// Partial focus starting at `start` and finished after `minutes` minutes.
fn partial_focus(e: &mut Engine, start: i64, minutes: i64, task: Option<String>) {
    e.start_focus(start, task).unwrap();
    let stop = start + minutes * MIN;
    run(e, start, stop);
    e.finish(stop).unwrap();
}

/// The selected day as the renderer receives it over `history_query`.
fn history_json(e: &Engine, day: &str, now: i64) -> Value {
    let week = e.history(day, now).unwrap();
    serde_json::to_value(&week).unwrap()["selected"].clone()
}

fn assert_summary(d: &Value, pomodoros: i64, tasks_completed: i64, drinks_logged: i64) {
    assert_eq!(
        d["pomodoros"],
        json!(pomodoros),
        "selected-day pomodoros in {d}"
    );
    assert_eq!(
        d["tasksCompleted"],
        json!(tasks_completed),
        "selected-day tasksCompleted in {d}"
    );
    assert_eq!(
        d["drinksLogged"],
        json!(drinks_logged),
        "selected-day drinksLogged in {d}"
    );
}

#[test]
fn one_full_focus_plus_two_partial_minutes_counts_one_pomodoro() {
    let t0 = at(14, 9, 0, 0);
    let mut e = fresh(t0);
    full_focus(&mut e, t0, None);
    partial_focus(&mut e, t0 + 30 * MIN, 1, None);
    partial_focus(&mut e, t0 + 35 * MIN, 1, None);
    let now = t0 + 60 * MIN;

    let d = history_json(&e, "2026-12-14", now);
    assert_eq!(
        (d["focusMs"].as_i64(), d["partialMs"].as_i64()),
        (Some(27 * MIN), Some(2 * MIN)),
        "27 minutes made of one full session and two partial minutes"
    );
    assert_eq!(d["entries"].as_array().unwrap().len(), 3);
    assert_summary(&d, 1, 0, 0);
}

#[test]
fn tasks_completed_counts_distinct_tasks_done_that_day_not_sessions() {
    let t0 = at(14, 9, 0, 0);
    let mut e = fresh(t0);
    let a = e.task_create(t0, "Write spec", None).unwrap();
    let b = e.task_create(t0, "Review PR", None).unwrap();
    let c = e.task_create(t0, "Plan sprint", None).unwrap();

    full_focus(&mut e, t0, Some(a.clone()));
    partial_focus(&mut e, t0 + 30 * MIN, 10, Some(a.clone()));
    full_focus(&mut e, t0 + 50 * MIN, Some(c.clone()));

    let now = t0 + 80 * MIN;
    let before = history_json(&e, "2026-12-14", now);
    assert_eq!(
        (before["focusMs"].as_i64(), before["pomodoros"].as_i64()),
        (Some(60 * MIN), Some(2)),
        "existing focus totals before tasks are checked off"
    );

    // A has two sessions, B has none; both are marked done that day; C stays open.
    e.task_set_done(now + MIN, &a, true).unwrap();
    e.task_set_done(now + 2 * MIN, &a, true).unwrap();
    e.task_set_done(now + 3 * MIN, &b, true).unwrap();
    let d = history_json(&e, "2026-12-14", now + 4 * MIN);
    assert_eq!(d["entries"].as_array().unwrap().len(), 3, "three sessions");
    assert_summary(&d, 2, 2, 0);
    assert_eq!(
        (
            d["focusMs"].as_i64(),
            d["breakMs"].as_i64(),
            d["partialMs"].as_i64(),
            d["pomodoros"].as_i64(),
        ),
        (Some(60 * MIN), Some(0), Some(10 * MIN), Some(2)),
        "existing totals do not change when tasks are marked done"
    );

    // Unchecking A removes it from that day; B still counts.
    e.task_set_done(now + 5 * MIN, &a, false).unwrap();
    let after_uncheck = history_json(&e, "2026-12-14", now + 6 * MIN);
    assert_summary(&after_uncheck, 2, 1, 0);
    assert_eq!(after_uncheck["entries"], d["entries"]);

    // Re-marking A done again counts it again for the day, and C (done on another day) does not
    // appear on Monday.
    e.task_set_done(now + 7 * MIN, &a, true).unwrap();
    e.task_set_done(at(15, 9, 0, 0), &c, true).unwrap();
    let mon = history_json(&e, "2026-12-14", at(15, 10, 0, 0));
    let tue = history_json(&e, "2026-12-15", at(15, 10, 0, 0));
    assert_summary(&mon, 2, 2, 0);
    assert_summary(&tue, 0, 1, 0);
}

#[test]
fn drinks_logged_excludes_reminders_skips_and_undone_drinks() {
    let t0 = at(14, 9, 0, 0);
    let mut e = fresh(t0);

    // Drink 1 stays; drink 2 is undone right away and must never count.
    e.water_log(t0 + 2 * MIN, WaterKind::Drank, None).unwrap();
    e.water_log(t0 + 5 * MIN, WaterKind::Drank, None).unwrap();
    let undone = e
        .snapshot(t0 + 5 * MIN)
        .unwrap()
        .water
        .last_drink_id
        .expect("latest drink can be undone");
    e.water_undo(t0 + 6 * MIN, &undone).unwrap();
    assert_eq!(
        history_json(&e, "2026-12-14", t0 + 6 * MIN)["drinksLogged"],
        json!(1),
        "an undone drink is not counted"
    );

    // A completed focus, then a break nudge answered Drank: one more drink, reminders excluded.
    full_focus(&mut e, t0 + 10 * MIN, None);
    let break1 = t0 + 70 * MIN;
    e.start_break(break1).unwrap();
    let nudge = e
        .snapshot(break1)
        .unwrap()
        .water
        .nudge
        .expect("break card nudge");
    assert!(!nudge.timed, "break reminder, not a timed reminder");
    e.water_log(break1 + 10 * SEC, WaterKind::Drank, Some(&nudge.id))
        .unwrap();
    run(&mut e, break1 + 10 * SEC, break1 + 6 * MIN);
    assert_eq!(
        history_json(&e, "2026-12-14", break1 + 6 * MIN)["drinksLogged"],
        json!(2),
        "answering the break reminder with Drank logs one drink; the nudge row adds none"
    );

    // Another break nudge answered Skip adds no drink.
    let focus2 = break1 + 50 * MIN;
    full_focus(&mut e, focus2, None);
    let break2 = focus2 + 30 * MIN;
    e.start_break(break2).unwrap();
    let skip_nudge = e
        .snapshot(break2)
        .unwrap()
        .water
        .nudge
        .expect("second break card nudge");
    e.water_log(break2 + 10 * SEC, WaterKind::Skip, Some(&skip_nudge.id))
        .unwrap();
    run(&mut e, break2 + 10 * SEC, break2 + 6 * MIN);
    assert_eq!(
        history_json(&e, "2026-12-14", break2 + 6 * MIN)["drinksLogged"],
        json!(2),
        "a skipped nudge and its reminder rows add no drink"
    );

    // Timed reminders also write nudge rows and never count as drinks.
    let timed_on = break2 + 20 * MIN;
    e.water_settings(
        timed_on,
        WaterSettings {
            enabled: true,
            interval_min: 60,
            target: None,
            timed_min: Some(30),
        },
    )
    .unwrap();
    run(&mut e, timed_on, timed_on + 31 * MIN);
    let timed = e
        .snapshot(timed_on + 31 * MIN)
        .unwrap()
        .water
        .nudge
        .expect("timed reminder due");
    assert!(timed.timed, "timed reminder card");
    assert_eq!(
        history_json(&e, "2026-12-14", timed_on + 31 * MIN)["drinksLogged"],
        json!(2),
        "a timed reminder record is not a drink"
    );
    let timed_off = timed_on + 32 * MIN;
    e.water_settings(
        timed_off,
        WaterSettings {
            enabled: true,
            interval_min: 60,
            target: None,
            timed_min: None,
        },
    )
    .unwrap();

    // A panel drink later that day counts, and the existing focus/break totals are unchanged.
    let drink3 = timed_off + 20 * MIN;
    e.water_log(drink3, WaterKind::Drank, None).unwrap();
    let now = drink3 + MIN;
    let d = history_json(&e, "2026-12-14", now);
    assert_summary(&d, 2, 0, 3);
    assert_eq!(
        (
            d["focusMs"].as_i64(),
            d["breakMs"].as_i64(),
            d["pomodoros"].as_i64(),
            d["entries"].as_array().unwrap().len(),
        ),
        (Some(50 * MIN), Some(10 * MIN), Some(2), 4),
        "drinks and reminders never change focus, break, Pomodoro or timeline entries"
    );
    assert_eq!(
        e.snapshot(now).unwrap().water.drinks_today,
        3,
        "matches the water header's own day count"
    );

    // Midnight: a drink logged at 00:00 belongs to the next day, not Monday.
    e.water_log(at(15, 0, 0, 0), WaterKind::Drank, None)
        .unwrap();
    let mon = history_json(&e, "2026-12-14", at(15, 0, 1, 0));
    let tue = history_json(&e, "2026-12-15", at(15, 0, 1, 0));
    assert_summary(&mon, 2, 0, 3);
    assert_summary(&tue, 0, 0, 1);
}

#[test]
fn changing_the_selected_date_shows_that_days_own_summary() {
    let t0 = at(14, 9, 0, 0);
    let mut e = fresh(t0);
    let a = e.task_create(t0, "Write spec", None).unwrap();
    let b = e.task_create(t0, "Review PR", None).unwrap();
    let c = e.task_create(t0, "Send notes", None).unwrap();

    // Monday 14 December: 1 Pomodoro, 1 task completed, 1 drink.
    full_focus(&mut e, t0, Some(a.clone()));
    e.task_set_done(t0 + 26 * MIN, &a, true).unwrap();
    e.water_log(t0 + 27 * MIN, WaterKind::Drank, None).unwrap();

    // Tuesday 15 December stays completely empty.

    // Wednesday 16 December: 1 Pomodoro, 35 focus minutes (10 partial), 2 tasks, 2 drinks.
    let wed = at(16, 9, 0, 0);
    full_focus(&mut e, wed, Some(b.clone()));
    partial_focus(&mut e, wed + 30 * MIN, 5, Some(b.clone()));
    partial_focus(&mut e, wed + 40 * MIN, 5, Some(b.clone()));
    e.task_set_done(wed + 60 * MIN, &b, true).unwrap();
    e.task_set_done(wed + 90 * MIN, &c, true).unwrap();
    e.water_log(wed + 70 * MIN, WaterKind::Drank, None).unwrap();
    e.water_log(wed + 80 * MIN, WaterKind::Drank, None).unwrap();
    let now = wed + 2 * 60 * MIN;

    let mon = history_json(&e, "2026-12-14", now);
    assert_summary(&mon, 1, 1, 1);
    assert_eq!(
        (mon["focusMs"].as_i64(), mon["partialMs"].as_i64()),
        (Some(25 * MIN), Some(0))
    );

    let tue = history_json(&e, "2026-12-15", now);
    assert_summary(&tue, 0, 0, 0);
    assert_eq!(
        (
            tue["focusMs"].as_i64(),
            tue["breakMs"].as_i64(),
            tue["partialMs"].as_i64(),
            tue["entries"].as_array().unwrap().len(),
        ),
        (Some(0), Some(0), Some(0), 0),
        "an empty day stays empty"
    );
    assert!(tue["tasksCompleted"].is_i64() && tue["drinksLogged"].is_i64());

    let wednesday = history_json(&e, "2026-12-16", now);
    assert_summary(&wednesday, 1, 2, 2);
    assert_eq!(
        (
            wednesday["focusMs"].as_i64(),
            wednesday["partialMs"].as_i64(),
            wednesday["entries"].as_array().unwrap().len(),
        ),
        (Some(35 * MIN), Some(10 * MIN), 3),
        "selected day's own focus totals and timeline"
    );

    // Empty days in neighbouring weeks also read zero.
    for day in ["2026-12-13", "2026-12-21"] {
        let d = history_json(&e, day, now);
        assert_summary(&d, 0, 0, 0);
    }
}

#[test]
fn local_midnight_partitions_focus_credit_tasks_and_drinks() {
    let t0 = at(14, 23, 50, 0);
    let mut e = fresh(t0);
    let a = e.task_create(t0, "Write spec", None).unwrap();
    let b = e.task_create(t0, "Review PR", None).unwrap();

    // A focus from 23:50 to 00:15 splits 10m/15m; the Pomodoro is credited on Tuesday.
    e.start_focus(t0, Some(a.clone())).unwrap();
    run(&mut e, t0, at(15, 0, 15, 1));

    // Tasks and drinks exactly on either side of local midnight.
    e.task_set_done(at(14, 23, 59, 59), &a, true).unwrap();
    e.task_set_done(at(15, 0, 0, 0), &b, true).unwrap();
    e.water_log(at(14, 23, 59, 59), WaterKind::Drank, None)
        .unwrap();
    e.water_log(at(15, 0, 0, 0), WaterKind::Drank, None)
        .unwrap();
    // Marking A done again the next day never moves its completion day.
    e.task_set_done(at(15, 0, 20, 0), &a, true).unwrap();

    let now = at(15, 0, 30, 0);
    let mon = history_json(&e, "2026-12-14", now);
    assert_summary(&mon, 0, 1, 1);
    assert_eq!(
        (
            mon["focusMs"].as_i64(),
            mon["entries"].as_array().unwrap().len()
        ),
        (Some(10 * MIN), 1)
    );
    let tue = history_json(&e, "2026-12-15", now);
    assert_summary(&tue, 1, 1, 1);
    assert_eq!(
        (
            tue["focusMs"].as_i64(),
            tue["entries"].as_array().unwrap().len()
        ),
        (Some(15 * MIN), 1)
    );
}

#[test]
fn a_task_deleted_after_being_done_that_day_keeps_its_dated_count() {
    let t0 = at(14, 9, 0, 0);
    let mut e = fresh(t0);
    let a = e.task_create(t0, "Write spec", None).unwrap();
    let keep = e.task_create(t0, "Review PR", None).unwrap();
    e.task_set_done(t0 + 10 * MIN, &a, true).unwrap();
    e.task_set_done(t0 + 11 * MIN, &keep, true).unwrap();
    e.task_delete(&a).unwrap();

    let d = history_json(&e, "2026-12-14", t0 + 20 * MIN);
    assert_summary(&d, 0, 2, 0);
    assert_eq!(d["tasksCompleted"], json!(2));
}

#[test]
fn an_empty_database_reports_zero_summary_numbers() {
    let now = at(16, 12, 0, 0);
    let e = fresh(now);
    let d = history_json(&e, "2026-12-16", now);
    assert_summary(&d, 0, 0, 0);
    assert_eq!(
        (
            d["focusMs"].as_i64(),
            d["breakMs"].as_i64(),
            d["partialMs"].as_i64(),
            d["entries"].as_array().unwrap().len(),
        ),
        (Some(0), Some(0), Some(0), 0)
    );
    assert!(d["tasksCompleted"].is_i64() && d["drinksLogged"].is_i64());
}
