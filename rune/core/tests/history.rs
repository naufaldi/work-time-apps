//! History read model (US-119, US-123, P12, P15): week strip, day timeline and totals,
//! driven through the engine with a fake clock at local wall times.
use chrono::{Local, NaiveDate, TimeZone};
use work_time_core::engine::Engine;
use work_time_core::model::{CommandError, DayHistory, HistoryWeek};

const MIN: i64 = 60_000;
const STEP: i64 = 10_000;

/// Local wall time on 2026-12-<d> (Monday 14 … Sunday 20), as epoch ms.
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

/// Completed 25-min focus starting at `start`, then Start break at `break_at` (if any).
fn full_focus(e: &mut Engine, start: i64, task: Option<String>) -> i64 {
    e.start_focus(start, task).unwrap();
    let deadline = start + 25 * MIN;
    run(e, start, deadline + 1_000);
    deadline
}

fn week(e: &Engine, day: &str, now: i64) -> HistoryWeek {
    e.history(day, now).unwrap()
}

fn strip(w: &HistoryWeek) -> Vec<(String, i64)> {
    w.days.iter().map(|d| (d.day.clone(), d.focus_ms)).collect()
}

fn assert_no_double_count(d: &DayHistory) {
    let entries_focus: i64 = d
        .entries
        .iter()
        .filter(|x| x.kind == "focus")
        .map(|x| x.counted_ms)
        .sum();
    let entries_break: i64 = d
        .entries
        .iter()
        .filter(|x| x.kind == "break")
        .map(|x| x.counted_ms)
        .sum();
    let cat_focus: i64 = d
        .categories
        .iter()
        .filter(|c| c.kind == "focus")
        .map(|c| c.ms)
        .sum();
    let cat_break: i64 = d
        .categories
        .iter()
        .filter(|c| c.kind == "break")
        .map(|c| c.ms)
        .sum();
    assert_eq!(entries_focus, d.focus_ms, "entries add up to total focus");
    assert_eq!(cat_focus, d.focus_ms, "categories add up to total focus");
    assert_eq!(entries_break, d.break_ms, "entries add up to total break");
    assert_eq!(cat_break, d.break_ms, "break row equals total break");
}

#[test]
fn a_general_focus_from_13_58_to_14_23_is_one_25_minute_entry() {
    let t0 = at(14, 13, 58);
    let mut e = fresh(t0);
    full_focus(&mut e, t0, None);
    let now = at(14, 15, 0);
    let w = week(&e, "2026-12-14", now);

    assert_eq!(w.week_start, "2026-12-14");
    assert_eq!(w.days.len(), 7);
    assert_eq!(
        w.days[0],
        work_time_core::model::HistoryDay {
            day: "2026-12-14".into(),
            focus_ms: 25 * MIN
        }
    );
    assert!(w.days[1..].iter().all(|d| d.focus_ms == 0));

    let d = &w.selected;
    assert_eq!(d.day, "2026-12-14");
    assert_eq!(d.entries.len(), 1, "exactly one entry: {:?}", d.entries);
    let x = &d.entries[0];
    assert_eq!(
        (
            x.kind,
            x.start_ms,
            x.end_ms,
            x.counted_ms,
            x.category.as_str(),
            x.outcome
        ),
        (
            "focus",
            t0,
            at(14, 14, 23),
            25 * MIN,
            "General",
            Some("completed")
        )
    );
    assert!(x.this_device);
    assert_eq!(
        (d.focus_ms, d.break_ms, d.partial_ms, d.pomodoros),
        (25 * MIN, 0, 0, 1)
    );
    let cats: Vec<_> = d
        .categories
        .iter()
        .map(|c| (c.name.as_str(), c.kind, c.ms))
        .collect();
    assert_eq!(
        cats,
        vec![("General", "focus", 25 * MIN), ("Break", "break", 0)]
    );
    assert_no_double_count(d);

    // Asking again, or while the Outside-cycle gap keeps growing, changes nothing.
    run(&mut e, at(14, 14, 23) + 1_000, at(14, 14, 40));
    let again = week(&e, "2026-12-14", at(14, 14, 40));
    assert_eq!((again.days, again.selected), (w.days, w.selected));
}

#[test]
fn a_paused_focus_is_one_entry_counting_only_unpaused_minutes() {
    let t0 = at(15, 9, 0);
    let mut e = fresh(t0);
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    e.pause(t0 + 10 * MIN).unwrap();
    run(&mut e, t0 + 10 * MIN, t0 + 13 * MIN);
    e.resume(t0 + 13 * MIN).unwrap();
    run(&mut e, t0 + 13 * MIN, t0 + 28 * MIN + 1_000);
    e.start_break(t0 + 29 * MIN).unwrap();
    run(&mut e, t0 + 29 * MIN, t0 + 35 * MIN);

    let d = week(&e, "2026-12-15", t0 + 40 * MIN).selected;
    let focus: Vec<_> = d.entries.iter().filter(|x| x.kind == "focus").collect();
    assert_eq!(focus.len(), 1, "two segments, one session, one entry");
    assert_eq!(
        (focus[0].start_ms, focus[0].end_ms, focus[0].counted_ms),
        (t0, t0 + 28 * MIN, 25 * MIN)
    );
    assert_eq!(
        (d.focus_ms, d.break_ms, d.pomodoros),
        (25 * MIN, 5 * MIN, 1)
    );
    let brk: Vec<_> = d.entries.iter().filter(|x| x.kind == "break").collect();
    assert_eq!(brk.len(), 1);
    assert_eq!(
        (brk[0].start_ms, brk[0].end_ms, brk[0].category.as_str()),
        (t0 + 29 * MIN, t0 + 34 * MIN, "Break")
    );
    assert_no_double_count(&d);
}

#[test]
fn a_partial_focus_adds_minutes_but_no_pomodoro() {
    let t0 = at(16, 10, 0);
    let mut e = fresh(t0);
    let task = e.task_create(t0, "Fix login bug", None).unwrap();
    full_focus(&mut e, t0, None);
    e.start_focus(t0 + 30 * MIN, Some(task)).unwrap();
    run(&mut e, t0 + 30 * MIN, t0 + 48 * MIN);
    e.finish(t0 + 48 * MIN).unwrap();
    run(&mut e, t0 + 48 * MIN, t0 + 80 * MIN);

    let d = week(&e, "2026-12-16", t0 + 80 * MIN).selected;
    assert_eq!(
        (d.focus_ms, d.partial_ms, d.pomodoros),
        (43 * MIN, 18 * MIN, 1)
    );
    let partial = d
        .entries
        .iter()
        .find(|x| x.outcome == Some("partial"))
        .unwrap();
    assert_eq!(
        (partial.counted_ms, partial.task_title.as_deref()),
        (18 * MIN, Some("Fix login bug"))
    );
    assert_eq!(
        d.entries
            .iter()
            .filter(|x| x.outcome == Some("completed"))
            .count(),
        1
    );
    assert_no_double_count(&d);
}

#[test]
fn an_empty_day_and_an_empty_database_show_zero() {
    let now = at(17, 12, 0);
    let e = fresh(now);
    let w = week(&e, "2026-12-17", now);
    assert_eq!(w.week_start, "2026-12-14");
    assert!(w.days.iter().all(|d| d.focus_ms == 0));
    let d = &w.selected;
    assert!(d.entries.is_empty());
    assert_eq!(
        (d.focus_ms, d.break_ms, d.partial_ms, d.pomodoros),
        (0, 0, 0, 0)
    );
    assert_eq!(
        d.categories.len(),
        1,
        "only the Break row: {:?}",
        d.categories
    );
    assert_eq!(
        (d.categories[0].name.as_str(), d.categories[0].ms),
        ("Break", 0)
    );
}

#[test]
fn a_running_focus_is_not_counted_until_it_finishes() {
    let t0 = at(18, 9, 0);
    let mut e = fresh(t0);
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 12 * MIN);
    let d = week(&e, "2026-12-18", t0 + 12 * MIN).selected;
    assert!(d.entries.is_empty());
    assert_eq!(d.focus_ms, e.day_stats(t0 + 12 * MIN).unwrap().focus_ms);
}

#[test]
fn a_focus_across_midnight_splits_minutes_and_credits_the_next_day() {
    let t0 = at(14, 23, 50);
    let mut e = fresh(t0);
    full_focus(&mut e, t0, None);
    let now = at(15, 1, 0);
    let w = week(&e, "2026-12-14", now);
    assert_eq!(
        &strip(&w)[..2],
        &[
            ("2026-12-14".to_string(), 10 * MIN),
            ("2026-12-15".to_string(), 15 * MIN)
        ]
    );
    let mon = &w.selected;
    assert_eq!(
        (mon.focus_ms, mon.pomodoros, mon.entries.len()),
        (10 * MIN, 0, 1)
    );
    assert_eq!(mon.entries[0].counted_ms, 10 * MIN);
    let tue = week(&e, "2026-12-15", now).selected;
    assert_eq!(
        (tue.focus_ms, tue.pomodoros, tue.entries.len()),
        (15 * MIN, 1, 1)
    );
    assert_no_double_count(mon);
    assert_no_double_count(&tue);
}

#[test]
fn extra_focus_counts_on_its_gap_day_and_in_its_entry() {
    let t0 = at(19, 9, 0);
    let mut e = fresh(t0);
    let deadline = full_focus(&mut e, t0, None);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 7).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    let d = week(&e, "2026-12-19", deadline + 13 * MIN).selected;
    let f = d.entries.iter().find(|x| x.kind == "focus").unwrap();
    assert_eq!((f.counted_ms, f.extra_min), (32 * MIN, 7));
    assert_eq!(
        (d.focus_ms, d.break_ms, d.pomodoros),
        (32 * MIN, 5 * MIN, 1)
    );
    assert_eq!(
        d.focus_ms,
        e.day_stats(deadline + 13 * MIN).unwrap().focus_ms,
        "matches Today"
    );
    assert_no_double_count(&d);
}

#[test]
fn the_week_runs_monday_to_sunday_and_totals_match_its_days() {
    let mut e = fresh(at(14, 8, 0));
    full_focus(&mut e, at(14, 9, 0), None);
    e.start_focus(at(20, 9, 0), None).unwrap();
    run(&mut e, at(20, 9, 0), at(20, 9, 18));
    e.finish(at(20, 9, 18)).unwrap();
    let now = at(20, 12, 0);
    for day in ["2026-12-14", "2026-12-17", "2026-12-20"] {
        let w = week(&e, day, now);
        assert_eq!(w.week_start, "2026-12-14");
        let focus: Vec<i64> = w.days.iter().map(|d| d.focus_ms).collect();
        assert_eq!(focus, vec![25 * MIN, 0, 0, 0, 0, 0, 18 * MIN]);
        assert_eq!(w.days[6].day, "2026-12-20");
        assert_eq!(
            w.selected.focus_ms,
            w.days.iter().find(|d| d.day == day).unwrap().focus_ms
        );
    }
    // The next week starts on Monday 21 and is empty.
    let next = week(&e, "2026-12-21", now);
    assert_eq!(next.week_start, "2026-12-21");
    assert!(next.days.iter().all(|d| d.focus_ms == 0));
}

#[test]
fn another_profile_database_never_shows_this_profiles_sessions() {
    let t0 = at(14, 13, 58);
    let mut a = fresh(t0);
    full_focus(&mut a, t0, None);
    let b = fresh(t0);
    let w = week(&b, "2026-12-14", at(14, 15, 0));
    assert!(w.days.iter().all(|d| d.focus_ms == 0));
    assert!(w.selected.entries.is_empty());
}

#[test]
fn a_malformed_day_is_rejected() {
    let e = fresh(at(14, 9, 0));
    for bad in [
        "",
        "2026-13-40",
        "14-12-2026",
        "2026-12-14' OR 1=1 --",
        "2026-12-14T00:00",
        "+262142-12-31",
        "-262143-01-01",
        "262142-12-31",
    ] {
        assert!(
            matches!(e.history(bad, at(14, 9, 0)), Err(CommandError::Invalid(_))),
            "{bad} should be invalid"
        );
    }
}

#[test]
fn the_calendar_edge_is_rejected_without_breaking_later_queries() {
    let mut e = fresh(at(14, 13, 58));
    full_focus(&mut e, at(14, 13, 58), None);
    assert!(matches!(
        e.history("+262142-12-31", at(14, 15, 0)),
        Err(CommandError::Invalid(_))
    ));
    assert!(e.history("9999-12-31", at(14, 15, 0)).is_ok());
    let w = week(&e, "2026-12-14", at(14, 15, 0));
    assert_eq!(w.selected.focus_ms, 25 * MIN);
}

#[test]
fn an_edit_across_the_week_boundary_shows_only_on_its_gap_day() {
    // Sunday 20, 23:50 -> Monday 21, 00:15; 7 edited minutes after the deadline.
    let t0 = at(20, 23, 50);
    let mut e = fresh(t0);
    let deadline = full_focus(&mut e, t0, None);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    let gap = e
        .snapshot(deadline + 7 * MIN)
        .unwrap()
        .gap_edit
        .unwrap()
        .gap_id;
    e.set_extra_focus(&gap, 7).unwrap();
    let now = deadline + 20 * MIN;
    let sun = week(&e, "2026-12-20", now).selected;
    let mon = week(&e, "2026-12-21", now).selected;
    let sun_focus = sun.entries.iter().find(|x| x.kind == "focus").unwrap();
    let mon_focus = mon.entries.iter().find(|x| x.kind == "focus").unwrap();
    assert_eq!((sun_focus.counted_ms, sun_focus.extra_min), (10 * MIN, 0));
    assert_eq!((mon_focus.counted_ms, mon_focus.extra_min), (22 * MIN, 7));
    assert_eq!((sun.pomodoros, mon.pomodoros), (0, 1));
    assert_no_double_count(&sun);
    assert_no_double_count(&mon);
}

#[test]
fn a_short_stopped_focus_still_counts_its_seconds() {
    let t0 = at(17, 9, 0);
    let mut e = fresh(t0);
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 30_000);
    e.finish(t0 + 30_000).unwrap();
    let w = week(&e, "2026-12-17", t0 + MIN);
    let d = &w.selected;
    assert_eq!(
        (d.focus_ms, d.partial_ms, d.pomodoros, d.entries.len()),
        (30_000, 30_000, 0, 1)
    );
    assert_eq!(w.days[3].focus_ms, 30_000);
    assert_no_double_count(d);
}

#[test]
fn history_and_snapshot_name_the_same_profile() {
    let dir = std::env::temp_dir().join(format!("wt-history-{}", std::process::id()));
    let profile = dir.join("profiles").join("acct-user_1-abc");
    std::fs::create_dir_all(&profile).unwrap();
    let now = at(14, 9, 0);
    let e = Engine::open(&profile.join("work-time.db"), now).unwrap();
    assert_eq!(e.snapshot(now).unwrap().profile, "acct-user_1-abc");
    assert_eq!(week(&e, "2026-12-14", now).profile, "acct-user_1-abc");
    drop(e);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(fresh(now).snapshot(now).unwrap().profile, "local");
}

#[test]
fn this_computers_sessions_keep_their_label_when_its_profile_is_recreated() {
    let base = std::env::temp_dir().join(format!("wt-device-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let profile = base.join("profiles").join("acct-user_ana-x");
    std::fs::create_dir_all(&profile).unwrap();
    let db = profile.join("work-time.db");
    let start = at(15, 9, 0);
    let mut e = Engine::open(&db, start).unwrap();
    e.start_focus(start, None).unwrap();
    run(&mut e, start, start + 25 * MIN + STEP);
    e.finish(start + 26 * MIN).ok();
    drop(e);
    let conn = rusqlite::Connection::open(&db).unwrap();
    let session: (String, String, i64, i64, String) = conn
        .query_row(
            "SELECT id, device_id, started_at, credited_at, credit_day FROM sessions",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    drop(conn);

    // "Delete this computer's copy", then the account's work comes back from sync.
    std::fs::remove_dir_all(&profile).unwrap();
    std::fs::create_dir_all(&profile).unwrap();
    let e = Engine::open(&db, start + 30 * MIN).unwrap();
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute(
        "INSERT INTO sessions (id, device_id, category, started_at, ended_at, outcome, credited_at, credit_day)
         VALUES (?1, ?2, 'General', ?3, ?4, 'completed', ?4, ?5)",
        rusqlite::params![session.0, session.1, session.2, session.3, session.4],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO segments (session_id, task_id, start, end) VALUES (?1, NULL, ?2, ?3)",
        rusqlite::params![session.0, session.2, session.3],
    )
    .unwrap();
    let w = e.history("2026-12-15", start + 30 * MIN).unwrap();
    let focus: Vec<_> = w
        .selected
        .entries
        .iter()
        .filter(|x| x.kind == "focus")
        .collect();
    assert_eq!(focus.len(), 1);
    assert!(
        focus[0].this_device,
        "a session recorded on this computer still reads This device"
    );

    let other = base.join("profiles").join("local");
    std::fs::create_dir_all(&other).unwrap();
    drop(Engine::open(&other.join("work-time.db"), start).unwrap());
    let id = |p: &std::path::Path| -> String {
        rusqlite::Connection::open(p)
            .unwrap()
            .query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
                r.get(0)
            })
            .unwrap()
    };
    assert_eq!(
        id(&other.join("work-time.db")),
        session.1,
        "every profile on one install shares its device id"
    );
}

// --- History edits: extra focus (US-110), linking later (US-120), categories (P15) ---

fn task_of(e: &Engine, id: &str) -> work_time_core::model::TaskView {
    e.tasks().unwrap().into_iter().find(|t| t.id == id).unwrap()
}

fn focus_entry(d: &DayHistory) -> &work_time_core::model::HistoryEntry {
    d.entries.iter().find(|x| x.kind == "focus").unwrap()
}

/// A completed 25-min focus, Start break 7 minutes after the deadline, and the break run out.
fn focus_with_a_seven_minute_gap(e: &mut Engine, start: i64, task: Option<String>) -> i64 {
    let deadline = full_focus(e, start, task);
    run(e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    run(e, deadline + 7 * MIN, deadline + 13 * MIN);
    deadline + 13 * MIN
}

#[test]
fn history_names_the_gap_and_an_edit_replaces_the_value_inside_it() {
    let t0 = at(14, 9, 0);
    let mut e = fresh(t0);
    let task = e.task_create(t0, "Write spec", None).unwrap();
    let now = focus_with_a_seven_minute_gap(&mut e, t0, Some(task.clone()));

    let before = week(&e, "2026-12-14", now).selected;
    let entry = focus_entry(&before);
    assert_eq!(entry.task_id.as_deref(), Some(task.as_str()));
    let gap = entry.gap_id.clone().expect("the gap that starts today");
    assert_eq!((entry.max_extra_min, entry.extra_min), (Some(7), 0));

    // 5 then 7 is 7, never 12; above the gap and negative are refused and change nothing.
    e.set_extra_focus(&gap, 5).unwrap();
    e.set_extra_focus(&gap, 7).unwrap();
    assert!(matches!(
        e.set_extra_focus(&gap, 8),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        e.set_extra_focus(&gap, -1),
        Err(CommandError::Invalid(_))
    ));

    let after = week(&e, "2026-12-14", now).selected;
    let f = focus_entry(&after);
    assert_eq!((f.counted_ms, f.extra_min), (32 * MIN, 7));
    assert_eq!(
        (
            after.focus_ms,
            after.break_ms,
            after.pomodoros,
            after.partial_ms
        ),
        (32 * MIN, 5 * MIN, 1, 0),
        "extra focus adds minutes, never a Pomodoro or break time"
    );
    assert_eq!(
        after.focus_ms,
        e.day_stats(now).unwrap().focus_ms,
        "Today shows the same total"
    );
    assert_eq!(
        (task_of(&e, &task).pomodoros, task_of(&e, &task).focus_ms),
        (1, 32 * MIN),
        "the linked to-do gains the minutes and keeps its single Pomodoro"
    );
    assert_no_double_count(&after);

    // Setting it back to 0 takes the edit away again.
    e.set_extra_focus(&gap, 0).unwrap();
    let zero = week(&e, "2026-12-14", now).selected;
    assert_eq!((zero.focus_ms, zero.pomodoros), (25 * MIN, 1));
    assert_eq!(focus_entry(&zero).extra_min, 0);
}

#[test]
fn only_a_gap_that_has_ended_can_be_edited() {
    let t0 = at(15, 9, 0);
    let mut e = fresh(t0);
    // A partial focus never has a gap.
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 18 * MIN);
    e.finish(t0 + 18 * MIN).unwrap();
    let partial = week(&e, "2026-12-15", t0 + 20 * MIN).selected;
    assert_eq!(
        (
            focus_entry(&partial).gap_id.clone(),
            focus_entry(&partial).max_extra_min
        ),
        (None, None)
    );

    // A completed focus whose Outside cycle is still open names its gap but cannot be edited yet.
    let t1 = at(15, 11, 0);
    let deadline = full_focus(&mut e, t1, None);
    let open = week(&e, "2026-12-15", deadline + 3 * MIN).selected;
    let entry = open
        .entries
        .iter()
        .find(|x| x.outcome == Some("completed"))
        .unwrap();
    assert_eq!(entry.start_ms, t1);
    let gap = entry.gap_id.clone().expect("the open gap");
    assert_eq!(entry.max_extra_min, None);
    assert!(matches!(
        e.set_extra_focus(&gap, 1),
        Err(CommandError::NotAllowed(_))
    ));
    assert_eq!(open.focus_ms, 18 * MIN + 25 * MIN);
    assert_eq!(open.pomodoros, 1);
}

#[test]
fn linking_a_finished_session_moves_its_minutes_and_pomodoro_and_never_the_day() {
    let t0 = at(16, 9, 0);
    let mut e = fresh(t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let bug = e.task_create(t0, "Fix login bug", None).unwrap();
    let now = focus_with_a_seven_minute_gap(&mut e, t0, None);

    let before = week(&e, "2026-12-16", now).selected;
    let entry = focus_entry(&before);
    assert_eq!(
        (entry.task_id.clone(), entry.task_title.clone()),
        (None, None)
    );
    let session = entry.id.clone();
    let gap = entry.gap_id.clone().unwrap();
    e.set_extra_focus(&gap, 7).unwrap();
    let before = week(&e, "2026-12-16", now).selected;

    e.link_session(&session, Some(&spec)).unwrap();
    let after = week(&e, "2026-12-16", now).selected;
    assert_eq!(
        (
            after.focus_ms,
            after.break_ms,
            after.pomodoros,
            after.partial_ms
        ),
        (
            before.focus_ms,
            before.break_ms,
            before.pomodoros,
            before.partial_ms
        ),
        "the day does not change"
    );
    assert_eq!((after.focus_ms, after.pomodoros), (32 * MIN, 1));
    assert_eq!(
        (
            focus_entry(&after).task_id.as_deref(),
            focus_entry(&after).task_title.as_deref()
        ),
        (Some(spec.as_str()), Some("Write spec"))
    );
    assert_eq!(
        (task_of(&e, &spec).pomodoros, task_of(&e, &spec).focus_ms),
        (1, 32 * MIN),
        "minutes, the Pomodoro and the extra focus follow the to-do"
    );
    assert_eq!(
        (task_of(&e, &bug).pomodoros, task_of(&e, &bug).focus_ms),
        (0, 0)
    );

    // Linking again moves the attribution; nothing is duplicated.
    e.link_session(&session, Some(&bug)).unwrap();
    assert_eq!(
        (task_of(&e, &spec).pomodoros, task_of(&e, &spec).focus_ms),
        (0, 0)
    );
    assert_eq!(
        (task_of(&e, &bug).pomodoros, task_of(&e, &bug).focus_ms),
        (1, 32 * MIN)
    );
    let again = week(&e, "2026-12-16", now).selected;
    assert_eq!(
        (again.entries.len(), again.focus_ms, again.pomodoros),
        (before.entries.len(), 32 * MIN, 1)
    );

    // A to-do that does not exist is refused and changes nothing.
    assert!(matches!(
        e.link_session(&session, Some("no-such-task")),
        Err(CommandError::NotFound(_))
    ));
    assert_eq!(
        (task_of(&e, &bug).pomodoros, task_of(&e, &bug).focus_ms),
        (1, 32 * MIN)
    );

    // Clearing it makes the session untitled again, with its minutes and Pomodoro intact.
    e.link_session(&session, None).unwrap();
    assert_eq!(
        (task_of(&e, &spec).pomodoros, task_of(&e, &bug).pomodoros),
        (0, 0)
    );
    let untitled = week(&e, "2026-12-16", now).selected;
    assert_eq!(focus_entry(&untitled).task_title, None);
    assert_eq!((untitled.focus_ms, untitled.pomodoros), (32 * MIN, 1));
    assert_no_double_count(&untitled);
}

#[test]
fn linking_a_partial_session_moves_its_minutes_and_no_pomodoro() {
    let t0 = at(17, 9, 0);
    let mut e = fresh(t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 18 * MIN);
    e.finish(t0 + 18 * MIN).unwrap();
    let d = week(&e, "2026-12-17", t0 + 20 * MIN).selected;
    let session = focus_entry(&d).id.clone();
    assert_eq!(focus_entry(&d).outcome, Some("partial"));

    e.link_session(&session, Some(&spec)).unwrap();
    let t = task_of(&e, &spec);
    assert_eq!(
        (t.pomodoros, t.focus_ms, t.partial_ms),
        (0, 18 * MIN, 18 * MIN)
    );
    let after = week(&e, "2026-12-17", t0 + 20 * MIN).selected;
    assert_eq!(
        (after.focus_ms, after.partial_ms, after.pomodoros),
        (18 * MIN, 18 * MIN, 0)
    );
    assert_eq!(
        focus_entry(&after).task_title.as_deref(),
        Some("Write spec")
    );
}

#[test]
fn a_running_focus_and_an_unknown_id_are_refused() {
    let t0 = at(18, 9, 0);
    let mut e = fresh(t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    let running = e.snapshot(t0 + 10 * MIN).unwrap().session_id.unwrap();

    assert!(matches!(
        e.link_session(&running, Some(&spec)),
        Err(CommandError::NotAllowed(_))
    ));
    assert!(matches!(
        e.link_session("no-such-session", Some(&spec)),
        Err(CommandError::NotFound(_))
    ));
    assert!(matches!(
        e.set_session_category("no-such-session", "Study"),
        Err(CommandError::NotFound(_))
    ));
    let s = e.snapshot(t0 + 10 * MIN).unwrap();
    assert_eq!((s.phase, s.task_id, s.task_title), ("focus", None, None));
}

#[test]
fn a_category_can_be_set_at_start_while_running_and_later() {
    let t0 = at(19, 9, 0);
    let mut e = fresh(t0);
    assert_eq!(
        e.categories().unwrap(),
        vec!["General".to_string()],
        "an empty profile suggests only the default"
    );

    // At the start, trimmed.
    e.start_focus_in(t0, None, Some("  Study  ".into()))
        .unwrap();
    let running = e.snapshot(t0).unwrap().session_id.unwrap();
    // While it runs.
    e.set_session_category(&running, "Deep work").unwrap();
    let deadline = t0 + 25 * MIN;
    run(&mut e, t0, deadline + 1_000);
    run(&mut e, deadline + 1_000, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    run(&mut e, deadline + 7 * MIN, deadline + 13 * MIN);
    let now = deadline + 13 * MIN;
    assert_eq!(
        focus_entry(&week(&e, "2026-12-19", now).selected).category,
        "Deep work"
    );

    // A second focus keeps the default, and is tagged later from History.
    let t1 = at(19, 14, 0);
    full_focus(&mut e, t1, None);
    let now = t1 + 26 * MIN;
    let d = week(&e, "2026-12-19", now).selected;
    let second = d
        .entries
        .iter()
        .find(|x| x.kind == "focus" && x.start_ms == t1)
        .unwrap()
        .id
        .clone();
    assert_eq!(
        d.entries
            .iter()
            .find(|x| x.kind == "focus" && x.start_ms == t1)
            .unwrap()
            .category,
        "General"
    );
    e.set_session_category(&second, "Study").unwrap();

    for bad in ["", "   ", "x".repeat(41).as_str(), "two\nlines"] {
        assert!(
            matches!(
                e.set_session_category(&second, bad),
                Err(CommandError::Invalid(_))
            ),
            "{bad:?} is refused"
        );
    }
    let d = week(&e, "2026-12-19", now).selected;
    assert_eq!(
        d.entries
            .iter()
            .find(|x| x.kind == "focus" && x.start_ms == t1)
            .unwrap()
            .category,
        "Study",
        "a refused value changes nothing"
    );
    let cats: Vec<_> = d
        .categories
        .iter()
        .map(|c| (c.name.as_str(), c.kind, c.ms))
        .collect();
    assert_eq!(
        cats,
        vec![
            ("Deep work", "focus", 25 * MIN),
            ("Study", "focus", 25 * MIN),
            ("Break", "break", 5 * MIN)
        ],
        "History totals focus by category; breaks stay in their own row"
    );
    assert_eq!(
        (d.focus_ms, d.break_ms, d.pomodoros),
        (50 * MIN, 5 * MIN, 2)
    );
    assert_no_double_count(&d);
    assert_eq!(
        e.categories().unwrap(),
        vec![
            "Deep work".to_string(),
            "Study".to_string(),
            "General".to_string()
        ]
    );
}

#[test]
fn edits_never_change_counted_time_outcome_or_credit() {
    let t0 = at(20, 9, 0);
    let mut e = fresh(t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let now = focus_with_a_seven_minute_gap(&mut e, t0, None);
    let before = week(&e, "2026-12-20", now).selected;
    let entry = focus_entry(&before);
    let (session, gap) = (entry.id.clone(), entry.gap_id.clone().unwrap());
    let today_before = e.day_stats(now).unwrap();

    e.link_session(&session, Some(&spec)).unwrap();
    e.set_session_category(&session, "Study").unwrap();
    e.set_extra_focus(&gap, 4).unwrap();

    let after = week(&e, "2026-12-20", now).selected;
    let f = focus_entry(&after);
    assert_eq!(
        (f.start_ms, f.end_ms, f.outcome),
        (entry.start_ms, entry.end_ms, entry.outcome),
        "the interval and its outcome are untouched"
    );
    assert_eq!(f.counted_ms, entry.counted_ms + 4 * MIN);
    assert_eq!(
        (after.pomodoros, after.partial_ms, after.break_ms),
        (before.pomodoros, before.partial_ms, before.break_ms)
    );
    let today_after = e.day_stats(now).unwrap();
    assert_eq!(
        (
            today_after.pomodoros,
            today_after.focus_ms - today_before.focus_ms
        ),
        (today_before.pomodoros, 4 * MIN)
    );
    assert_eq!(after.entries.len(), before.entries.len(), "no extra entry");
    assert_no_double_count(&after);
}

#[test]
fn an_id_from_another_profile_changes_nothing_here() {
    let t0 = at(21, 9, 0);
    let mut a = fresh(t0);
    let task = a.task_create(t0, "Ana's task", None).unwrap();
    let now = focus_with_a_seven_minute_gap(&mut a, t0, None);
    let day = week(&a, "2026-12-21", now).selected;
    let (session, gap) = (
        focus_entry(&day).id.clone(),
        focus_entry(&day).gap_id.clone().unwrap(),
    );

    let mut b = fresh(t0);
    assert!(matches!(
        b.link_session(&session, Some(&task)),
        Err(CommandError::NotFound(_))
    ));
    assert!(matches!(
        b.set_session_category(&session, "Study"),
        Err(CommandError::NotFound(_))
    ));
    assert!(matches!(
        b.set_extra_focus(&gap, 1),
        Err(CommandError::NotFound(_))
    ));
    let w = week(&b, "2026-12-21", now);
    assert!(w.days.iter().all(|d| d.focus_ms == 0));
    assert!(w.selected.entries.is_empty());
    assert!(b.tasks().unwrap().is_empty());
}

/// SESS-18 final, AC2: a to-do deleted after sessions were linked to it keeps their minutes
/// and Pomodoros as untitled, a later link to it is refused, and linking it to a live to-do
/// moves the whole session there once.
#[test]
fn a_deleted_linked_to_do_keeps_its_time_untitled_and_refuses_a_later_link() {
    let t0 = at(22, 9, 0);
    let mut e = fresh(t0);
    let spec = e.task_create(t0, "Write spec", None).unwrap();
    let doomed = e.task_create(t0, "Doomed", None).unwrap();
    let now = focus_with_a_seven_minute_gap(&mut e, t0, None);
    let before = week(&e, "2026-12-22", now).selected;
    let session = focus_entry(&before).id.clone();
    let gap = focus_entry(&before).gap_id.clone().unwrap();
    e.set_extra_focus(&gap, 3).unwrap();
    e.link_session(&session, Some(&doomed)).unwrap();
    let linked = week(&e, "2026-12-22", now).selected;
    assert_eq!(focus_entry(&linked).task_title.as_deref(), Some("Doomed"));
    assert_eq!(
        (
            task_of(&e, &doomed).pomodoros,
            task_of(&e, &doomed).focus_ms
        ),
        (1, 28 * MIN)
    );
    let stats = e.day_stats(now).unwrap();

    e.task_delete(&doomed).unwrap();

    assert!(
        matches!(
            e.link_session(&session, Some(&doomed)),
            Err(CommandError::NotFound(_))
        ),
        "a link to a deleted to-do is refused"
    );
    let after = week(&e, "2026-12-22", now).selected;
    assert_eq!(
        (
            focus_entry(&after).task_id.clone(),
            focus_entry(&after).task_title.clone()
        ),
        (None, None),
        "the session reads untitled"
    );
    assert_eq!(
        (
            after.focus_ms,
            after.break_ms,
            after.partial_ms,
            after.pomodoros
        ),
        (
            linked.focus_ms,
            linked.break_ms,
            linked.partial_ms,
            linked.pomodoros
        ),
        "the minutes and the Pomodoro stay"
    );
    assert_eq!(e.day_stats(now).unwrap(), stats);
    assert_eq!(e.tasks().unwrap().len(), 1, "only the live to-do is left");
    assert_eq!(
        (task_of(&e, &spec).pomodoros, task_of(&e, &spec).focus_ms),
        (0, 0)
    );
    assert_no_double_count(&after);

    e.link_session(&session, Some(&spec)).unwrap();
    let moved = week(&e, "2026-12-22", now).selected;
    assert_eq!(
        focus_entry(&moved).task_title.as_deref(),
        Some("Write spec")
    );
    assert_eq!(
        (task_of(&e, &spec).pomodoros, task_of(&e, &spec).focus_ms),
        (1, 28 * MIN),
        "minutes, Pomodoro and extra focus follow the to-do"
    );
    assert_eq!(
        (moved.focus_ms, moved.pomodoros),
        (after.focus_ms, after.pomodoros)
    );
    assert_no_double_count(&moved);
}

/// SESS-18 final, AC2: naming a run from Today and linking its finished session from History
/// are two ways to attribute the same time. Either way a minute and a Pomodoro belong to one
/// to-do, and the to-dos add up to the day.
#[test]
fn naming_a_run_and_linking_its_finished_session_never_count_a_minute_twice() {
    let t0 = at(23, 9, 0);
    let mut e = fresh(t0);
    let write = e.task_create(t0, "Write spec", None).unwrap();
    let plan = e.task_create(t0, "Plan sprint", None).unwrap();
    let last = e.task_create(t0, "Ship it", None).unwrap();

    // An untitled run named after 5 minutes: the open stretch belongs to the to-do it was
    // named for. Switching to another to-do at 10 minutes splits the rest off.
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 5 * MIN);
    e.start_focus(t0 + 5 * MIN, Some(write.clone())).unwrap();
    run(&mut e, t0 + 5 * MIN, t0 + 10 * MIN);
    e.start_focus(t0 + 10 * MIN, Some(plan.clone())).unwrap();
    run(&mut e, t0 + 10 * MIN, t0 + 25 * MIN + 1_000);
    let now = t0 + 26 * MIN;
    let named = week(&e, "2026-12-23", now).selected;
    assert_eq!((named.focus_ms, named.pomodoros), (25 * MIN, 1));
    assert_eq!(
        (task_of(&e, &write).focus_ms, task_of(&e, &write).pomodoros),
        (10 * MIN, 0)
    );
    assert_eq!(
        (task_of(&e, &plan).focus_ms, task_of(&e, &plan).pomodoros),
        (15 * MIN, 1)
    );

    // Linking the finished session from History moves all of it to one to-do.
    let session = focus_entry(&named).id.clone();
    e.link_session(&session, Some(&last)).unwrap();
    let linked = week(&e, "2026-12-23", now).selected;
    assert_eq!((linked.focus_ms, linked.pomodoros), (25 * MIN, 1));
    assert_eq!(focus_entry(&linked).task_title.as_deref(), Some("Ship it"));
    for id in [&write, &plan] {
        assert_eq!(
            (task_of(&e, id).focus_ms, task_of(&e, id).pomodoros),
            (0, 0),
            "the earlier to-dos keep nothing of it"
        );
    }
    assert_eq!(
        (task_of(&e, &last).focus_ms, task_of(&e, &last).pomodoros),
        (25 * MIN, 1)
    );
    assert_eq!(
        e.tasks().unwrap().iter().map(|t| t.focus_ms).sum::<i64>(),
        linked.focus_ms,
        "to-do effort adds up to the day, once"
    );
    assert_no_double_count(&linked);

    // Clearing it leaves the minutes and the Pomodoro untitled.
    e.link_session(&session, None).unwrap();
    let cleared = week(&e, "2026-12-23", now).selected;
    assert_eq!((cleared.focus_ms, cleared.pomodoros), (25 * MIN, 1));
    assert_eq!(focus_entry(&cleared).task_title, None);
    assert!(e
        .tasks()
        .unwrap()
        .iter()
        .all(|t| t.focus_ms == 0 && t.pomodoros == 0));
    assert_no_double_count(&cleared);
}
