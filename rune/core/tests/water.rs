//! Water reminders and drink logging (PRD P8, US-118, §5; TRD §3.3), driven through the
//! engine with a fake clock, the same way the scheduler and commands drive it.
use rusqlite::Connection;
use work_time_core::engine::Engine;
use work_time_core::model::{Alert, CommandError};
use work_time_core::water::{WaterKind, WaterSettings};

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

fn run(e: &mut Engine, from: i64, to: i64) -> Vec<Alert> {
    let mut alerts = Vec::new();
    let mut t = from + SEC;
    while t <= to {
        alerts.extend(e.tick(t).unwrap());
        t += 15 * SEC;
    }
    alerts.extend(e.tick(to).unwrap());
    alerts
}

fn fresh() -> Engine {
    Engine::open_in_memory(T0).unwrap()
}

/// Focus from `at` to its 25:00 deadline, then press Start break `late` after it.
/// Returns the moment the break started.
fn focus_then_break(e: &mut Engine, at: i64, late: i64) -> i64 {
    e.start_focus(at, None).unwrap();
    run(e, at, at + 25 * MIN + late);
    let click = at + 25 * MIN + late;
    let alerts = e.start_break(click).unwrap();
    assert!(
        matches!(alerts.as_slice(), [Alert::BreakStarted { .. }]),
        "start_break sends one Break started alert (NAU-395): {alerts:?}"
    );
    click
}

fn nudge_id(e: &Engine, now: i64) -> String {
    e.snapshot(now)
        .unwrap()
        .water
        .nudge
        .expect("an open nudge")
        .id
}

/// Presses Drank or Skip on the open card, the way the renderer does: with its id.
fn answer(e: &mut Engine, now: i64, kind: WaterKind) -> String {
    let id = nudge_id(e, now);
    e.water_log(now, kind, Some(&id)).unwrap();
    id
}

/// Log a drink from the panel.
fn drink(e: &mut Engine, now: i64) {
    e.water_log(now, WaterKind::Drank, None).unwrap();
}

fn nudge_open(e: &Engine, now: i64) -> bool {
    e.snapshot(now).unwrap().water.nudge.is_some()
}

#[test]
fn a_nudge_appears_only_when_a_break_starts_and_never_during_focus() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 20 * MIN);
    assert!(!nudge_open(&e, T0 + 20 * MIN), "no nudge mid-focus");
    run(&mut e, T0 + 20 * MIN, T0 + 27 * MIN);
    assert_eq!(e.snapshot(T0 + 27 * MIN).unwrap().phase, "focusOver");
    assert!(!nudge_open(&e, T0 + 27 * MIN), "no nudge outside the cycle");
    let click = T0 + 27 * MIN;
    e.start_break(click).unwrap();
    let s = e.snapshot(click).unwrap();
    assert_eq!(s.phase, "break");
    assert_eq!(s.water.nudge.as_ref().map(|n| n.at), Some(click));
    // A repeated Start break (double click) adds no second nudge.
    let id = s.water.nudge.unwrap().id;
    e.start_break(click + SEC).unwrap();
    assert_eq!(e.snapshot(click + SEC).unwrap().water.nudge.unwrap().id, id);
}

#[test]
fn the_break_and_its_deadline_are_identical_with_reminders_on_or_off() {
    let mut on = fresh();
    let mut off = fresh();
    off.water_settings(
        T0,
        WaterSettings {
            enabled: false,
            interval_min: 60,
            target: None,
            timed_min: None,
        },
    )
    .unwrap();
    let c1 = focus_then_break(&mut on, T0, 2 * MIN);
    let c2 = focus_then_break(&mut off, T0, 2 * MIN);
    let (a, b) = (on.snapshot(c1).unwrap(), off.snapshot(c2).unwrap());
    assert!(a.water.nudge.is_some());
    assert!(b.water.nudge.is_none(), "disabled reminders never nudge");
    assert_eq!(a.phase, b.phase);
    assert_eq!(a.break_deadline_ms, Some(c1 + 5 * MIN));
    assert_eq!(a.break_deadline_ms, b.break_deadline_ms);
    assert_eq!(a.today, b.today);
    // Answering the nudge mid-break leaves the break exactly as it was.
    answer(&mut on, c1 + MIN, WaterKind::Drank);
    let after = on.snapshot(c1 + MIN).unwrap();
    assert_eq!(after.break_deadline_ms, Some(c1 + 5 * MIN));
    assert_eq!(after.phase, "break");
    assert!(after.water.nudge.is_none());
    assert_eq!(after.water.drinks_today, 1);
}

#[test]
fn at_most_one_nudge_per_interval_counted_from_the_last_nudge_or_drink() {
    let mut e = fresh();
    // Break 1 at 25 min: nudge.
    let b1 = focus_then_break(&mut e, T0, 0);
    assert!(nudge_open(&e, b1));
    answer(&mut e, b1 + SEC, WaterKind::Skip);
    run(&mut e, b1, b1 + 5 * MIN);
    // Break 2 at about 55 min: within 60 min of the last nudge, so none, even after a skip.
    let b2 = focus_then_break(&mut e, b1 + 5 * MIN, 0);
    assert!(
        !nudge_open(&e, b2),
        "a skip never makes the next nudge sooner"
    );
    run(&mut e, b2, b2 + 5 * MIN);
    // Break 3 at about 85 min: 60 min have passed since the first nudge.
    let b3 = focus_then_break(&mut e, b2 + 5 * MIN, 0);
    assert!(b3 - b1 >= 60 * MIN);
    assert!(nudge_open(&e, b3));
    // A drink logged mid-focus restarts the interval too.
    answer(&mut e, b3 + SEC, WaterKind::Drank);
    run(&mut e, b3, b3 + 5 * MIN);
    e.start_focus(b3 + 5 * MIN, None).unwrap();
    let drink_at = b3 + 5 * MIN + 10 * MIN;
    drink(&mut e, drink_at);
    run(&mut e, b3 + 5 * MIN, b3 + 5 * MIN + 25 * MIN);
    let b4 = b3 + 5 * MIN + 25 * MIN + 40 * MIN;
    run(&mut e, b3 + 30 * MIN, b4);
    e.start_break(b4).unwrap();
    assert!(b4 - drink_at < 60 * MIN && b4 - b3 >= 60 * MIN);
    assert!(
        !nudge_open(&e, b4),
        "the drink mid-focus counts as the latest"
    );
}

#[test]
fn missed_nudges_never_queue_or_come_back() {
    let mut e = fresh();
    let b1 = focus_then_break(&mut e, T0, 0);
    assert!(nudge_open(&e, b1));
    // Ignore it: the break ends and the card goes with it.
    run(&mut e, b1, b1 + 6 * MIN);
    assert_eq!(e.snapshot(b1 + 6 * MIN).unwrap().phase, "breakOver");
    assert!(
        !nudge_open(&e, b1 + 6 * MIN),
        "the card ends with its break"
    );
    // Three hours of focus with no break: the ignored nudge is gone, and nothing piles up.
    let mut t = b1 + 6 * MIN;
    e.start_focus(t, None).unwrap();
    assert!(!nudge_open(&e, t), "a missed nudge expires with its cycle");
    run(&mut e, t, t + 180 * MIN);
    t += 180 * MIN;
    assert!(!nudge_open(&e, t));
    e.start_break(t).unwrap();
    assert!(nudge_open(&e, t), "one nudge at the next break");
    // Exactly one nudge row was added for those three hours.
    let id = answer(&mut e, t + SEC, WaterKind::Skip);
    assert!(!nudge_open(&e, t + SEC));
    e.water_log(t + 2 * SEC, WaterKind::Drank, Some(&id))
        .unwrap();
    assert_eq!(e.snapshot(t + 2 * SEC).unwrap().water.drinks_today, 0);
}

#[test]
fn answers_are_idempotent_and_never_touch_the_timer() {
    let mut e = fresh();
    let b = focus_then_break(&mut e, T0, MIN);
    let before = e.snapshot(b).unwrap();
    // The same Drank sent twice (double click, replayed IPC) counts once.
    let id = answer(&mut e, b + SEC, WaterKind::Drank);
    e.water_log(b + SEC, WaterKind::Drank, Some(&id)).unwrap();
    e.water_log(b + SEC, WaterKind::Skip, Some(&id)).unwrap();
    let s = e.snapshot(b + SEC).unwrap();
    assert_eq!(s.water.drinks_today, 1);
    assert!(s.water.nudge.is_none());
    assert_eq!(s.break_deadline_ms, before.break_deadline_ms);
    assert_eq!(s.phase, "break");
    // Skip without a card is refused, and a made-up id changes nothing.
    assert!(matches!(
        e.water_log(b + 2 * SEC, WaterKind::Skip, None),
        Err(CommandError::Invalid(_))
    ));
    e.water_log(b + 2 * SEC, WaterKind::Drank, Some("nope"))
        .unwrap();
    assert_eq!(e.snapshot(b + 2 * SEC).unwrap().water.drinks_today, 1);
}

#[test]
fn skip_then_drank_on_the_same_card_counts_nothing_and_stale_cards_are_ignored() {
    let mut e = fresh();
    let b1 = focus_then_break(&mut e, T0, 0);
    let first = answer(&mut e, b1 + SEC, WaterKind::Skip);
    e.water_log(b1 + 2 * SEC, WaterKind::Drank, Some(&first))
        .unwrap();
    assert_eq!(e.snapshot(b1 + 2 * SEC).unwrap().water.drinks_today, 0);
    // Two cycles later (past the interval), a new card. The old id still does nothing,
    // and the new card stays open.
    run(&mut e, b1, b1 + 5 * MIN);
    let b2 = focus_then_break(&mut e, b1 + 5 * MIN, 35 * MIN);
    let second = nudge_id(&e, b2);
    assert_ne!(first, second);
    e.water_log(b2 + SEC, WaterKind::Drank, Some(&first))
        .unwrap();
    let s = e.snapshot(b2 + SEC).unwrap().water;
    assert_eq!(s.drinks_today, 0);
    assert_eq!(s.nudge.map(|n| n.id), Some(second.clone()));
    // An answer after its cycle ended (next focus started) changes nothing either.
    run(&mut e, b2, b2 + 6 * MIN);
    e.start_focus(b2 + 6 * MIN, None).unwrap();
    e.water_log(b2 + 6 * MIN, WaterKind::Drank, Some(&second))
        .unwrap();
    assert_eq!(e.snapshot(b2 + 6 * MIN).unwrap().water.drinks_today, 0);
}

#[test]
fn a_drink_logged_while_reminders_are_off_retires_the_card_for_good() {
    let mut e = fresh();
    let on = WaterSettings {
        enabled: true,
        interval_min: 60,
        target: None,
        timed_min: None,
    };
    let b = focus_then_break(&mut e, T0, 0);
    assert!(nudge_open(&e, b));
    e.water_settings(
        b + SEC,
        WaterSettings {
            enabled: false,
            ..on
        },
    )
    .unwrap();
    drink(&mut e, b + 2 * SEC);
    e.water_settings(b + 3 * SEC, on).unwrap();
    let s = e.snapshot(b + 3 * SEC).unwrap().water;
    assert!(s.nudge.is_none(), "the old card never comes back");
    assert_eq!(s.drinks_today, 1);
    // Turning reminders off and on again without drinking doesn't revive a card either.
    let mut e = fresh();
    let b = focus_then_break(&mut e, T0, 0);
    e.water_settings(
        b + SEC,
        WaterSettings {
            enabled: false,
            ..on
        },
    )
    .unwrap();
    e.water_settings(b + 2 * SEC, on).unwrap();
    assert!(!nudge_open(&e, b + 2 * SEC));
}

#[test]
fn a_drink_from_the_panel_during_a_break_also_closes_the_card() {
    let mut e = fresh();
    let b = focus_then_break(&mut e, T0, 0);
    assert!(nudge_open(&e, b));
    drink(&mut e, b + SEC);
    let s = e.snapshot(b + SEC).unwrap().water;
    assert!(s.nudge.is_none());
    assert_eq!(s.drinks_today, 1);
}

#[test]
fn logging_a_drink_mid_focus_leaves_the_countdown_and_deadline_alone() {
    let mut e = fresh();
    e.start_focus(T0, None).unwrap();
    run(&mut e, T0, T0 + 10 * MIN);
    let before = e.snapshot(T0 + 10 * MIN).unwrap();
    drink(&mut e, T0 + 10 * MIN);
    let after = e.snapshot(T0 + 10 * MIN).unwrap();
    assert_eq!(after.water.drinks_today, 1);
    assert_eq!(after.phase, "focus");
    assert_eq!(after.deadline_ms, before.deadline_ms);
    assert_eq!(after.remaining_ms, before.remaining_ms);
    assert_eq!(after.session_id, before.session_id);
    assert!(
        after.water.nudge.is_none(),
        "drinking mid-focus opens no nudge"
    );
    let alerts = run(&mut e, T0 + 10 * MIN, T0 + 26 * MIN);
    assert_eq!(
        alerts
            .iter()
            .filter(|a| matches!(a, Alert::FocusDone { .. }))
            .count(),
        1
    );
    assert_eq!(e.day_stats(T0 + 26 * MIN).unwrap().pomodoros, 1);
}

#[test]
fn drinks_count_per_local_day_with_no_default_target() {
    let mut e = fresh();
    let s = e.snapshot(T0).unwrap();
    assert_eq!(s.water.target, None, "no default target");
    assert!(s.water.enabled);
    assert_eq!(s.water.interval_min, 60);
    drink(&mut e, T0);
    drink(&mut e, T0 + MIN);
    assert_eq!(e.snapshot(T0 + MIN).unwrap().water.drinks_today, 2);
    assert_eq!(
        e.snapshot(T0 + 48 * 60 * MIN).unwrap().water.drinks_today,
        0,
        "yesterday's drinks don't carry over"
    );
}

#[test]
fn settings_are_validated_and_disabling_hides_an_open_nudge() {
    let mut e = fresh();
    for bad in [
        WaterSettings {
            enabled: true,
            interval_min: 30,
            target: None,
            timed_min: None,
        },
        WaterSettings {
            enabled: true,
            interval_min: 60,
            target: Some(0),
            timed_min: None,
        },
        WaterSettings {
            enabled: true,
            interval_min: 60,
            target: Some(13),
            timed_min: None,
        },
    ] {
        assert!(matches!(
            e.water_settings(T0, bad),
            Err(CommandError::Invalid(_))
        ));
    }
    e.water_settings(
        T0,
        WaterSettings {
            enabled: true,
            interval_min: 90,
            target: Some(6),
            timed_min: None,
        },
    )
    .unwrap();
    let b = focus_then_break(&mut e, T0, 0);
    assert!(nudge_open(&e, b));
    e.water_settings(
        T0,
        WaterSettings {
            enabled: false,
            interval_min: 90,
            target: Some(6),
            timed_min: None,
        },
    )
    .unwrap();
    let s = e.snapshot(b + SEC).unwrap();
    assert!(s.water.nudge.is_none());
    assert_eq!((s.water.enabled, s.water.interval_min), (false, 90));
    assert_eq!(s.water.target, Some(6));
    // Logging still works with reminders off.
    drink(&mut e, b + 2 * SEC);
    assert_eq!(e.snapshot(b + 2 * SEC).unwrap().water.drinks_today, 1);
}

#[test]
fn water_and_settings_survive_relaunch_and_stay_in_their_profile() {
    // Today at 10:00 local time, so every step stays on one local day in any time zone.
    let t0 = {
        use chrono::{Local, NaiveTime, TimeZone};
        let day = Local::now().date_naive();
        Local
            .from_local_datetime(&day.and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap()))
            .earliest()
            .unwrap()
            .timestamp_millis()
    };
    let base = std::env::temp_dir().join(format!("wt-water-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let a = base.join("profiles").join("a");
    let b = base.join("profiles").join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    {
        let mut ea = Engine::open(&a.join("work-time.db"), t0).unwrap();
        ea.water_settings(
            t0,
            WaterSettings {
                enabled: true,
                interval_min: 120,
                target: Some(8),
                timed_min: None,
            },
        )
        .unwrap();
        drink(&mut ea, t0 - 180 * MIN);
        let brk = focus_then_break(&mut ea, t0, 0);
        assert!(nudge_open(&ea, brk));
    }
    let eb = Engine::open(&b.join("work-time.db"), t0 + 28 * MIN).unwrap();
    let sb = eb.snapshot(t0 + 28 * MIN).unwrap().water;
    assert_eq!(sb.drinks_today, 0, "B never sees A's drinks");
    assert_eq!((sb.interval_min, sb.target, sb.enabled), (60, None, true));
    assert!(sb.nudge.is_none());
    drop(eb);
    let mut ea = Engine::open(&a.join("work-time.db"), t0 + 28 * MIN).unwrap();
    ea.launch(t0 + 28 * MIN).unwrap();
    let sa = ea.snapshot(t0 + 28 * MIN).unwrap().water;
    assert_eq!(
        (sa.drinks_today, sa.interval_min, sa.target),
        (1, 120, Some(8))
    );
    assert!(
        sa.nudge.is_some(),
        "the open nudge survives a relaunch mid-break"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn breaks_while_reminders_are_off_leave_no_trace_on_the_interval() {
    let mut e = fresh();
    let on = WaterSettings {
        enabled: true,
        interval_min: 60,
        target: None,
        timed_min: None,
    };
    let b1 = focus_then_break(&mut e, T0, 0);
    assert!(nudge_open(&e, b1));
    e.water_settings(
        T0,
        WaterSettings {
            enabled: false,
            ..on
        },
    )
    .unwrap();
    run(&mut e, b1, b1 + 5 * MIN);
    // About 60 min after the first nudge, a break with reminders off.
    let b2 = focus_then_break(&mut e, b1 + 5 * MIN, 30 * MIN);
    assert!(b2 - b1 >= 60 * MIN);
    assert!(!nudge_open(&e, b2));
    e.water_settings(T0, on).unwrap();
    assert!(
        !nudge_open(&e, b2),
        "turning reminders back on mid-break shows nothing new"
    );
    run(&mut e, b2, b2 + 5 * MIN);
    // 30 min later: the off-break recorded nothing, so the interval runs from b1.
    let b3 = focus_then_break(&mut e, b2 + 5 * MIN, 0);
    assert!(b3 - b2 < 60 * MIN);
    assert!(nudge_open(&e, b3));
}

/// The "Water?" card belongs to the break it was raised for. It stays while the break runs
/// and is gone the moment the break ends, for every surface that reads the snapshot (Today,
/// Scene, the mini window). An answer that arrives after the break ended counts nothing.
#[test]
fn the_card_ends_with_its_break() {
    let mut e = fresh();
    let b = focus_then_break(&mut e, T0, 0);
    let id = nudge_id(&e, b);
    // One second before the break ends the card is still there.
    run(&mut e, b, b + 5 * MIN - SEC);
    let last = e.snapshot(b + 5 * MIN - SEC).unwrap();
    assert_eq!(last.phase, "break");
    assert!(
        last.water.nudge.is_some(),
        "the card is open during the break"
    );
    // The break ends: Break over, and the card goes with it.
    run(&mut e, b + 5 * MIN - SEC, b + 5 * MIN);
    let over = e.snapshot(b + 5 * MIN).unwrap();
    assert_eq!(over.phase, "breakOver");
    assert!(over.water.nudge.is_none(), "no card once the break is over");
    // Hours later it still has not come back.
    run(&mut e, b + 5 * MIN, b + 180 * MIN);
    let later = e.snapshot(b + 180 * MIN).unwrap();
    assert_eq!(later.phase, "breakOver");
    assert!(later.water.nudge.is_none(), "no card long after the break");
    // An answer replayed after the break ended (a stale click or event) counts nothing.
    e.water_log(b + 180 * MIN, WaterKind::Drank, Some(&id))
        .unwrap();
    assert_eq!(
        e.snapshot(b + 180 * MIN).unwrap().water.drinks_today,
        0,
        "an answer after the break ended logs no drink"
    );
}

#[test]
fn a_missed_card_cannot_be_answered_from_a_later_break() {
    let mut e = fresh();
    let b1 = focus_then_break(&mut e, T0, 0);
    let missed = nudge_id(&e, b1);
    run(&mut e, b1, b1 + 5 * MIN);
    let b2 = focus_then_break(&mut e, b1 + 5 * MIN, 35 * MIN);
    assert!(b2 - b1 >= 60 * MIN);
    e.water_log(b2 + SEC, WaterKind::Drank, Some(&missed))
        .unwrap();
    let s = e.snapshot(b2 + SEC).unwrap().water;
    assert_eq!(
        s.drinks_today, 0,
        "a stale card from an earlier break counts nothing"
    );
    assert!(s.nudge.is_some_and(|n| n.id != missed));
}

fn last_drink_id(e: &Engine, now: i64) -> String {
    e.snapshot(now)
        .unwrap()
        .water
        .last_drink_id
        .expect("a logged drink")
}

fn temp_db(tag: &str) -> std::path::PathBuf {
    let base = std::env::temp_dir().join(format!("wt-water-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base.join("work-time.db")
}

#[test]
fn undo_removes_only_the_latest_drink_within_five_minutes_and_keeps_dated_logs() {
    let t0 = {
        use chrono::{Local, NaiveTime, TimeZone};
        let day = Local::now().date_naive();
        Local
            .from_local_datetime(&day.and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap()))
            .earliest()
            .unwrap()
            .timestamp_millis()
    };
    let mut e = fresh();
    e.start_focus(t0, None).unwrap();
    run(&mut e, t0, t0 + 10 * MIN);
    let yesterday = t0 - 24 * 60 * MIN;
    e.water_log(yesterday, WaterKind::Drank, None).unwrap();
    e.water_log(t0 + 10 * MIN, WaterKind::Drank, None).unwrap();
    let id = last_drink_id(&e, t0 + 10 * MIN);
    let before = e.snapshot(t0 + 10 * MIN).unwrap();
    assert_eq!(before.water.drinks_today, 1, "only today's drink counts");
    assert_eq!(
        e.snapshot(yesterday + MIN).unwrap().water.drinks_today,
        1,
        "yesterday's drink stays on its own day"
    );

    e.water_undo(t0 + 10 * MIN + SEC, &id).unwrap();
    let after = e.snapshot(t0 + 10 * MIN + SEC).unwrap();
    assert_eq!(after.water.drinks_today, 0);
    assert_eq!(after.phase, "focus", "undo leaves the focus running");
    assert_eq!(after.deadline_ms, before.deadline_ms);
    assert_eq!(
        after.remaining_ms,
        Some(before.deadline_ms.unwrap() - (t0 + 10 * MIN + SEC))
    );
    assert_eq!(after.session_id, before.session_id);
    assert_eq!(
        e.snapshot(yesterday + MIN).unwrap().water.drinks_today,
        1,
        "the earlier dated log is untouched"
    );
    assert_eq!(
        last_drink_id(&e, t0 + 11 * MIN),
        last_drink_id(&e, yesterday + MIN),
        "yesterday's drink is the latest remaining one"
    );
    assert!(
        matches!(
            e.water_undo(t0 + 11 * MIN, &last_drink_id(&e, t0 + 11 * MIN)),
            Err(CommandError::Invalid(_))
        ),
        "an old dated drink cannot be undone"
    );
    e.water_undo(t0 + 11 * MIN, &id).unwrap();
    assert_eq!(
        e.snapshot(t0 + 11 * MIN).unwrap().water.drinks_today,
        0,
        "replaying undo changes nothing"
    );
}

#[test]
fn undo_refuses_older_drinks_and_bad_ids_and_expires_after_five_minutes() {
    let t0 = {
        use chrono::{Local, NaiveTime, TimeZone};
        let day = Local::now().date_naive();
        Local
            .from_local_datetime(&day.and_time(NaiveTime::from_hms_opt(10, 0, 0).unwrap()))
            .earliest()
            .unwrap()
            .timestamp_millis()
    };
    let mut e = fresh();
    drink(&mut e, t0);
    let first = last_drink_id(&e, t0);
    drink(&mut e, t0 + MIN);
    let second = last_drink_id(&e, t0 + MIN);
    assert!(matches!(
        e.water_undo(t0 + 2 * MIN, &first),
        Err(CommandError::Invalid(_))
    ));
    assert_eq!(e.snapshot(t0 + 2 * MIN).unwrap().water.drinks_today, 2);
    e.water_undo(t0 + 2 * MIN, &second).unwrap();
    assert_eq!(e.snapshot(t0 + 2 * MIN).unwrap().water.drinks_today, 1);
    e.water_undo(t0 + 2 * MIN, &second).unwrap();
    assert!(matches!(
        e.water_undo(t0 + 2 * MIN, "nope"),
        Err(CommandError::NotFound(_))
    ));
    let b = focus_then_break(&mut e, t0 + 80 * MIN, 0);
    let nudge = nudge_id(&e, b);
    let skipped = answer(&mut e, b + SEC, WaterKind::Skip);
    assert!(matches!(
        e.water_undo(b + 2 * SEC, &skipped),
        Err(CommandError::Invalid(_))
    ));
    assert!(matches!(
        e.water_undo(b + 2 * SEC, &nudge),
        Err(CommandError::Invalid(_))
    ));
    let at = b + 10 * MIN;
    drink(&mut e, at);
    let fresh_id = last_drink_id(&e, at);
    assert!(matches!(
        e.water_undo(at + 5 * MIN + SEC, &fresh_id),
        Err(CommandError::Invalid(_))
    ));
    assert_eq!(
        e.snapshot(at + 5 * MIN + SEC).unwrap().water.drinks_today,
        2,
        "an expired undo leaves the drink logged"
    );
    e.water_undo(at + 2 * MIN, &fresh_id).unwrap();
    assert_eq!(e.snapshot(at + 2 * MIN).unwrap().water.drinks_today, 1);
    let at2 = at + 10 * MIN;
    drink(&mut e, at2);
    let edge = last_drink_id(&e, at2);
    e.water_undo(at2 + 5 * MIN, &edge).unwrap();
    assert_eq!(
        e.snapshot(at2 + 5 * MIN).unwrap().water.drinks_today,
        1,
        "five minutes is still undoable"
    );
}

#[test]
fn timed_reminders_are_off_by_default_and_fire_mid_focus_without_touching_the_timer() {
    let mut e = fresh();
    let d = e.snapshot(T0).unwrap().water;
    assert_eq!(d.timed_min, None, "timed reminders are opt-in");
    assert_eq!(d.next_reminder_at, None);
    e.water_settings(
        T0,
        WaterSettings {
            enabled: false,
            interval_min: 60,
            target: None,
            timed_min: Some(30),
        },
    )
    .unwrap();
    assert_eq!(
        e.snapshot(T0).unwrap().water.next_reminder_at,
        Some(T0 + 30 * MIN)
    );

    let focus_at = T0 + 10 * MIN;
    e.start_focus(focus_at, None).unwrap();
    let before = e.snapshot(focus_at + SEC).unwrap();
    assert_eq!(before.phase, "focus");
    let alerts = run(&mut e, focus_at, T0 + 30 * MIN + 20 * SEC);
    assert!(
        matches!(alerts.as_slice(), [Alert::WaterDue { .. }]),
        "one Time for water alert for the timed card (NAU-395): {alerts:?}"
    );
    let mid = e.snapshot(T0 + 30 * MIN + SEC).unwrap();
    let nudge = mid.water.nudge.expect("a timed card mid-focus");
    assert!(nudge.timed, "the card names its timed source");
    assert!(
        nudge.at >= T0 + 30 * MIN && nudge.at <= T0 + 30 * MIN + 15 * SEC,
        "{}",
        nudge.at - T0
    );
    assert_eq!(mid.phase, "focus", "a water reminder never breaks focus");
    assert_eq!(mid.deadline_ms, before.deadline_ms);
    assert_eq!(mid.session_id, before.session_id);
    assert_eq!(mid.task_id, before.task_id);
    assert_eq!(mid.today, before.today);

    let answer_at = T0 + 31 * MIN;
    e.water_log(answer_at, WaterKind::Drank, Some(&nudge.id))
        .unwrap();
    let after = e.snapshot(answer_at).unwrap();
    assert_eq!(after.water.drinks_today, 1);
    assert!(after.water.nudge.is_none());
    assert_eq!(after.water.next_reminder_at, Some(answer_at + 30 * MIN));
    assert_eq!(after.phase, "focus");
    assert_eq!(after.deadline_ms, before.deadline_ms);

    let end = run(&mut e, answer_at, focus_at + 25 * MIN);
    assert_eq!(
        end.iter()
            .filter(|a| matches!(a, Alert::FocusDone { .. }))
            .count(),
        1
    );
    let over = e.snapshot(focus_at + 25 * MIN).unwrap();
    assert_eq!(over.phase, "focusOver");
    assert_eq!(over.today.pomodoros, 1);
    e.start_break(focus_at + 25 * MIN + SEC).unwrap();
    let brk = e.snapshot(focus_at + 25 * MIN + SEC).unwrap();
    assert_eq!(brk.phase, "break");
    assert!(
        brk.water.nudge.is_none(),
        "break reminders are opted out, so the break raises no card"
    );
}

#[test]
fn timed_nudges_never_stack_or_queue_and_turning_timed_off_retires_the_card() {
    let path = temp_db("timed");
    {
        let mut e = Engine::open(&path, T0).unwrap();
        e.water_settings(
            T0,
            WaterSettings {
                enabled: false,
                interval_min: 60,
                target: None,
                timed_min: Some(30),
            },
        )
        .unwrap();
        let _ = run(&mut e, T0, T0 + 2 * 60 * MIN);
        let s = e.snapshot(T0 + 2 * 60 * MIN).unwrap().water;
        let n = s.nudge.expect("an open timed card");
        assert!(n.timed);
        assert!(n.at >= T0 + 30 * MIN && n.at <= T0 + 30 * MIN + 15 * SEC);
        assert_eq!(s.next_reminder_at, Some(n.at + 30 * MIN));
        let _ = run(&mut e, T0 + 2 * 60 * MIN, T0 + 4 * 60 * MIN);
        let later = e.snapshot(T0 + 4 * 60 * MIN).unwrap().water;
        assert_eq!(
            later.nudge.map(|x| x.id),
            Some(n.id.clone()),
            "one quiet card stays open; intervals never queue or stack"
        );

        e.water_settings(
            T0 + 4 * 60 * MIN,
            WaterSettings {
                enabled: false,
                interval_min: 60,
                target: None,
                timed_min: None,
            },
        )
        .unwrap();
        let off = e.snapshot(T0 + 4 * 60 * MIN).unwrap().water;
        assert!(off.nudge.is_none(), "turning timed off removes its card");
        assert_eq!(off.timed_min, None);
        assert_eq!(off.next_reminder_at, None);

        let on_at = T0 + 4 * 60 * MIN + 2 * MIN;
        e.water_settings(
            on_at,
            WaterSettings {
                enabled: false,
                interval_min: 60,
                target: None,
                timed_min: Some(60),
            },
        )
        .unwrap();
        let re = e.snapshot(on_at).unwrap().water;
        assert!(re.nudge.is_none(), "the retired card never comes back");
        assert_eq!(re.next_reminder_at, Some(on_at + 60 * MIN));
        e.tick(on_at + 59 * MIN).unwrap();
        assert!(e.snapshot(on_at + 59 * MIN).unwrap().water.nudge.is_none());
        let _ = run(&mut e, on_at + 59 * MIN, on_at + 60 * MIN + 20 * SEC);
        let fresh = e
            .snapshot(on_at + 60 * MIN + 15 * SEC)
            .unwrap()
            .water
            .nudge
            .expect("the next timed card");
        assert!(fresh.timed);
        assert_ne!(fresh.id, n.id);
        assert!(
            fresh.at >= on_at + 60 * MIN && fresh.at <= on_at + 60 * MIN + 15 * SEC,
            "{}",
            fresh.at - on_at
        );
        let skip_at = fresh.at + SEC;
        e.water_log(skip_at, WaterKind::Skip, Some(&fresh.id))
            .unwrap();
        let after_skip = e.snapshot(skip_at).unwrap().water;
        assert!(after_skip.nudge.is_none());
        assert_eq!(after_skip.drinks_today, 0);
        assert_eq!(
            after_skip.next_reminder_at,
            Some(fresh.at + 60 * MIN),
            "a skip never makes the next reminder sooner"
        );
    }
    let c = Connection::open(&path).unwrap();
    let nudges: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM water WHERE kind = 'nudge' AND break_id IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(nudges, 2, "one card for each due period");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn missing_and_malformed_preferences_fall_back_independently() {
    let mut db = Connection::open_in_memory().unwrap();
    work_time_core::db::migrate(&mut db).unwrap();
    db.execute_batch(
        "INSERT INTO meta (key, value) VALUES
            ('water_interval_min', '90'), ('water_target', '13'), ('water_timed_min', '30min')",
    )
    .unwrap();
    assert_eq!(
        work_time_core::water::settings(&db).unwrap(),
        WaterSettings {
            enabled: true,
            interval_min: 90,
            target: None,
            timed_min: None,
        }
    );
    db.execute_batch(
        "INSERT OR REPLACE INTO meta (key, value) VALUES
            ('water_enabled', 'yes'), ('water_interval_min', '30'),
            ('water_target', '4'), ('water_timed_min', '90')",
    )
    .unwrap();
    assert_eq!(
        work_time_core::water::settings(&db).unwrap(),
        WaterSettings {
            enabled: false,
            interval_min: 60,
            target: Some(4),
            timed_min: Some(90),
        }
    );
}

#[test]
fn timed_settings_validate_persist_and_keep_the_break_opt_out() {
    let path = temp_db("settings");
    {
        let mut e = Engine::open(&path, T0).unwrap();
        for bad in [0, 15, 45, 120, -30] {
            assert!(
                matches!(
                    e.water_settings(
                        T0,
                        WaterSettings {
                            enabled: true,
                            interval_min: 60,
                            target: None,
                            timed_min: Some(bad),
                        },
                    ),
                    Err(CommandError::Invalid(_))
                ),
                "timed interval {bad} is refused"
            );
        }
        for ok in [30, 60, 90] {
            e.water_settings(
                T0,
                WaterSettings {
                    enabled: false,
                    interval_min: 120,
                    target: Some(8),
                    timed_min: Some(ok),
                },
            )
            .unwrap();
        }
        e.water_settings(
            T0,
            WaterSettings {
                enabled: false,
                interval_min: 120,
                target: Some(8),
                timed_min: Some(60),
            },
        )
        .unwrap();
        assert!(e.snapshot(T0).unwrap().water.nudge.is_none());
    }
    let mut e = Engine::open(&path, T0 + MIN).unwrap();
    let s = e.snapshot(T0 + MIN).unwrap().water;
    assert_eq!(
        (s.enabled, s.interval_min, s.target, s.timed_min),
        (false, 120, Some(8), Some(60))
    );
    assert_eq!(
        s.next_reminder_at,
        Some(T0 + 60 * MIN),
        "the timed anchor survives a relaunch"
    );
    let b = focus_then_break(&mut e, T0 + MIN, 0);
    assert!(
        !nudge_open(&e, b),
        "the stored break opt-out still raises no break card"
    );
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn old_water_rows_survive_the_migration_and_timed_nudges_can_be_stored() {
    let path = temp_db("migrate");
    {
        let e = Engine::open(&path, T0).unwrap();
        drop(e);
    }
    {
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "DROP TABLE water;
             CREATE TABLE water (
               id TEXT PRIMARY KEY,
               at INTEGER NOT NULL,
               kind TEXT NOT NULL CHECK (kind IN ('drank','skip','nudge')),
               break_id TEXT,
               answer TEXT CHECK (answer IS NULL OR answer IN ('drank','skip')),
               answered_at INTEGER,
               CHECK ((kind = 'nudge') = (break_id IS NOT NULL)),
               CHECK (kind = 'nudge' OR answer IS NULL)
             );
             CREATE INDEX water_kind_at ON water(kind, at);",
        )
        .unwrap();
        c.execute(
            "INSERT INTO water (id, at, kind) VALUES ('old-yesterday', ?1, 'drank')",
            [T0 - 24 * 60 * MIN],
        )
        .unwrap();
        c.execute(
            "INSERT INTO water (id, at, kind) VALUES ('old-today', ?1, 'drank')",
            [T0],
        )
        .unwrap();
        c.execute(
            "INSERT INTO water (id, at, kind, break_id, answer, answered_at) VALUES ('old-nudge', ?1, 'nudge', 'brk', 'drank', ?2)",
            rusqlite::params![T0 - MIN, T0],
        )
        .unwrap();
        c.execute(
            "INSERT INTO water (id, at, kind) VALUES ('old-skip', ?1, 'skip')",
            [T0 - 2 * MIN],
        )
        .unwrap();
        c.pragma_update(None, "user_version", 5).unwrap();
    }

    let mut e = Engine::open(&path, T0 + MIN).unwrap();
    let now = T0 + MIN;
    assert_eq!(
        e.snapshot(now).unwrap().water.drinks_today,
        1,
        "today's old drink still counts"
    );
    assert_eq!(
        e.snapshot(T0 - 24 * 60 * MIN + MIN)
            .unwrap()
            .water
            .drinks_today,
        1,
        "yesterday's old drink keeps its date"
    );
    let c = Connection::open(&path).unwrap();
    let row = |id: &str| {
        c.query_row(
            "SELECT at, kind, break_id, answer, answered_at FROM water WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            },
        )
        .unwrap()
    };
    assert_eq!(row("old-today"), (T0, "drank".into(), None, None, None));
    assert_eq!(
        row("old-yesterday"),
        (T0 - 24 * 60 * MIN, "drank".into(), None, None, None)
    );
    assert_eq!(
        row("old-nudge"),
        (
            T0 - MIN,
            "nudge".into(),
            Some("brk".into()),
            Some("drank".into()),
            Some(T0)
        )
    );
    assert_eq!(
        row("old-skip"),
        (T0 - 2 * MIN, "skip".into(), None, None, None)
    );
    drop(c);

    e.water_settings(
        now,
        WaterSettings {
            enabled: false,
            interval_min: 60,
            target: None,
            timed_min: Some(30),
        },
    )
    .unwrap();
    let _ = run(&mut e, now, now + 30 * MIN + 20 * SEC);
    let s = e.snapshot(now + 30 * MIN + 15 * SEC).unwrap().water;
    let n = s.nudge.expect("a timed nudge in the migrated table");
    assert!(n.timed);
    let c = Connection::open(&path).unwrap();
    let break_id: Option<String> = c
        .query_row("SELECT break_id FROM water WHERE id = ?1", [&n.id], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(break_id, None);
    drop(c);

    e.water_log(now + 31 * MIN, WaterKind::Drank, None).unwrap();
    let id = last_drink_id(&e, now + 31 * MIN);
    let c = Connection::open(&path).unwrap();
    let dirty: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM sync_dirty WHERE kind = 'water' AND record_id = ?1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dirty, 1, "the sync trigger was restored with the table");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
