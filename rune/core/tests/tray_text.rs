//! NAU-339: tray/menubar text in focus-done is static, names the finish time and offers both
//! Start 5-minute break and Start next focus.
use chrono::{Local, NaiveDate, TimeZone};
use work_time_core::engine::Engine;
use work_time_core::tray::tray_text;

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

fn tick_range(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + SEC;
    while t <= to {
        e.tick(t).unwrap();
        t += SEC;
    }
}

#[test]
fn tray_focus_done_is_static_and_offers_both_actions() {
    let t0 = local_at(9, 0);
    let deadline = t0 + 25 * MIN;
    let mut e = Engine::open_in_memory(t0).unwrap();
    e.start_focus(t0, None).unwrap();
    tick_range(&mut e, t0, deadline);

    let done = e.snapshot(deadline).unwrap();
    let view = tray_text(&done);
    assert_eq!(view.title, "Done 09:25");
    assert_eq!(
        view.tooltip,
        "Focus done · 25 min complete · finished 09:25"
    );
    assert_eq!(view.primary, ("Start 5-minute break", true));
    assert_eq!(view.secondary, ("Start next focus", true));
    assert!(!view.title.contains('+'), "no ticking +overtime title");
    assert!(!view.tooltip.contains('+'), "no ticking +overtime tooltip");

    // Just before +5: still no badge, text unchanged.
    tick_range(&mut e, deadline, deadline + 4 * MIN + 59 * SEC);
    let before = tray_text(&e.snapshot(deadline + 4 * MIN + 59 * SEC).unwrap());
    assert_eq!(before, view);

    // At +5 the badge appears; title/tooltip stay static from then on (also at +10:13).
    tick_range(
        &mut e,
        deadline + 4 * MIN + 59 * SEC,
        deadline + 10 * MIN + 13 * SEC,
    );
    let at_five = tray_text(&e.snapshot(deadline + 5 * MIN).unwrap());
    let at_ten = tray_text(&e.snapshot(deadline + 10 * MIN + 13 * SEC).unwrap());
    assert_eq!(at_five, at_ten, "tray text does not tick with elapsed time");
    assert_eq!(at_five.title, "Done 09:25 ●");
    assert_eq!(
        at_five.tooltip,
        "Focus done · 25 min complete · finished 09:25 · break waiting"
    );
    assert_eq!(at_five.primary.0, "Start 5-minute break");
    assert_eq!(at_five.secondary.0, "Start next focus");
}

#[test]
fn tray_other_phases_keep_their_live_clock_and_labels() {
    let t0 = local_at(9, 0);
    let mut e = Engine::open_in_memory(t0).unwrap();
    let idle = tray_text(&e.snapshot(t0).unwrap());
    assert_eq!(idle.title, "");
    assert_eq!(idle.tooltip, "Work Time · ready");
    assert_eq!(idle.primary, ("Start focus", true));
    assert_eq!(idle.secondary, ("Finish now (partial)", false));

    e.start_focus(t0, None).unwrap();
    let running = tray_text(&e.snapshot(t0).unwrap());
    assert_eq!(running.title, "25:00");
    assert_eq!(running.tooltip, "Focus · 25:00 left");
    assert_eq!(running.primary, ("Pause", true));

    e.pause(t0 + MIN).unwrap();
    let paused = tray_text(&e.snapshot(t0 + MIN).unwrap());
    assert_eq!(paused.title, "Paused 24:00");
    assert_eq!(paused.tooltip, "Focus paused · 24:00 left");
    assert_eq!(paused.primary, ("Resume", true));

    e.resume(t0 + 2 * MIN).unwrap();
    tick_range(&mut e, t0 + 2 * MIN, t0 + 27 * MIN);
    e.start_break(t0 + 27 * MIN).unwrap();
    let on_break = tray_text(&e.snapshot(t0 + 27 * MIN).unwrap());
    assert_eq!(on_break.title, "Break 05:00");
    assert_eq!(on_break.tooltip, "Break · 05:00 left");
    assert_eq!(on_break.primary, ("On break", false));
    assert_eq!(on_break.secondary, ("Start focus", false));
}
