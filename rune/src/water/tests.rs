//! What a person sees and does on Water, driven headless on the real engine (SQLite on a temp
//! profile, a test-driven clock) through the same request and reply path the engine's owner
//! uses. Expected words and numbers come from main's `Water.tsx`, `WaterLog.tsx`,
//! `WaterSummary.tsx`, `water.ts` and their bun tests, and from US-118 / P8 / D10; never from
//! this module's own helpers. Persistence is read back from a reopened engine.

use std::path::PathBuf;

use chrono::{Local, NaiveDate, TimeZone};
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Mods, Runtime, Tx};
use work_time_core::engine::Engine;
use work_time_core::model::Snapshot;

use super::*;

const MIN: i64 = 60_000;
const SIZE: (f32, f32) = (1100.0, 720.0);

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

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "wt-water-{name}-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("work-time.db")
}

/// The engine's owner as tests play it: requests wait in `outbox` until the next poll runs
/// them through [`execute`], exactly as the shell's funnel will (unless `hold`).
struct App {
    engine: Engine,
    db: PathBuf,
    snapshot: Snapshot,
    now: i64,
    water: WaterState,
    outbox: Vec<WaterRequest>,
    hold: bool,
    shown: bool,
    reduced: bool,
    sent: u32,
}

impl Host for App {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    fn now_ms(&self) -> i64 {
        self.now
    }
    fn water(&self) -> &WaterState {
        &self.water
    }
    fn water_mut(&mut self) -> &mut WaterState {
        &mut self.water
    }
    fn send(&mut self, request: WaterRequest) {
        self.sent += 1;
        self.outbox.push(request);
    }
    fn water_shown(&self) -> bool {
        self.shown
    }
    fn open_water(&mut self) {
        self.shown = true;
    }
}

impl App {
    fn open(db: PathBuf, now: i64) -> App {
        let engine = Engine::open(&db, now).unwrap();
        let snapshot = engine.snapshot(now).unwrap();
        App {
            engine,
            db,
            snapshot,
            now,
            water: WaterState::default(),
            outbox: Vec::new(),
            hold: false,
            shown: true,
            reduced: false,
            sent: 0,
        }
    }
    fn deliver(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        for request in std::mem::take(&mut self.outbox) {
            let answer = execute(&mut self.engine, self.now, request);
            if let Some(o) = answer.outcome {
                self.snapshot = o.snapshot;
            }
            changed |= receive(self, answer.reply, tx);
        }
        changed
    }
    /// Water as a fresh engine on the same file reads it: what was really saved.
    fn reopened(&self) -> WaterView {
        Engine::open(&self.db, self.now)
            .unwrap()
            .snapshot(self.now)
            .unwrap()
            .water
    }
}

fn unseeded<T>() -> T {
    unreachable!("seeded with with_state")
}

/// The window: the header control on a bar above Water, or above another surface.
fn view(s: &App, cx: &mut Cx<App>) -> El {
    if s.reduced {
        cx.reduced_motion(true);
    }
    let ui = Ui::install(cx);
    let body = if s.shown {
        super::view(s, cx)
    } else {
        let mut layer = Vec::new();
        overlay(s, &ui, &mut layer);
        with_layer(rune::col().w_full().h_full(), layer)
    };
    rune::el()
        .w_full()
        .h_full()
        .child(body)
        .child(rune::row().absolute(700.0, 10.0).child(header(s, &ui)))
}

fn on_poll(s: &mut App, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if !s.hold {
        changed |= s.deliver(tx);
    }
    changed |= poll(s, tx);
    if !s.hold && !s.outbox.is_empty() {
        tx.request_poll();
    }
    changed
}

fn window_with(app: App, size: (f32, f32)) -> Runtime<App> {
    let spec = AppSpec {
        poll: Some(on_poll),
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        ..AppSpec::new("Water", size, unseeded, view)
    };
    let mut rt = spec
        .with_state(app)
        .headless_runtime(size, Env::new(false, 1.0));
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

fn window(app: App) -> Runtime<App> {
    window_with(app, SIZE)
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
}

fn key(rt: &mut Runtime<App>, k: Key) {
    rt.key(KeyEvent {
        key: k,
        mods: Mods::default(),
    });
    settle(rt);
}

fn type_text(rt: &mut Runtime<App>, s: &str) {
    for ch in s.chars() {
        rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

fn retype(rt: &mut Runtime<App>, name: &str, words: &str) {
    rt.focus_by_role("textbox", name);
    settle(rt);
    key(rt, Key::End);
    for _ in 0..12 {
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::default(),
        });
    }
    settle(rt);
    type_text(rt, words);
    key(rt, Key::Enter);
}

/// Clicks a control, or, when it sits below the fold, reaches it with the keyboard as a
/// person would (focus scrolls it into view) and presses Space.
fn click(rt: &mut Runtime<App>, role: &str, name: &str) {
    let e = rt
        .find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?} on screen: {e:?}"));
    let [x, y, w, h] = e.rect;
    if x >= 0.0 && y >= 0.0 && x + w <= SIZE.0 && y + h <= SIZE.1 {
        rt.click_by_role(role, name);
    } else {
        rt.focus_by_role(role, name);
        settle(rt);
        rt.key(KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods::default(),
        });
    }
    settle(rt);
}

fn shown(rt: &Runtime<App>, role: &str, name: &str) -> bool {
    rt.find_by_role(role, name).is_ok_and(|e| !e.exiting)
}

fn texts(rt: &Runtime<App>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.0)
        .filter_map(|e| e.text)
        .collect()
}

fn says(rt: &Runtime<App>, words: &str) -> bool {
    texts(rt).iter().any(|t| t == words)
}

fn keyed(rt: &Runtime<App>, key: &str) -> Option<rune::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn text_of(rt: &Runtime<App>, key: &str) -> Option<String> {
    keyed(rt, key).and_then(|e| e.text)
}

fn toast(rt: &Runtime<App>) -> Option<String> {
    rt.state.water.toast().map(str::to_string)
}

fn fresh(name: &str, now: i64) -> App {
    App::open(temp_db(name), now)
}

/// Marks a drink as logged before amounts existed (main's count-only profiles).
fn forget_amount(db: &PathBuf, drink_id: &str) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.execute(
        "UPDATE water SET ml = NULL, name = NULL WHERE id = ?1",
        [drink_id],
    )
    .unwrap();
}

#[test]
fn one_click_on_the_header_drop_logs_the_usual_serving_and_undo_takes_it_back() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("header", now));
    click(
        &mut rt,
        "button",
        "Log Glass, 250 ml. No drinks logged today",
    );
    let w = rt.state.reopened();
    assert_eq!((w.drinks_today, w.ml_today), (1, 250), "one glass saved");
    assert_eq!(
        text_of(&rt, "water/header/count").as_deref(),
        Some("250 ml · 1")
    );
    assert_eq!(
        toast(&rt).as_deref(),
        Some("Glass · 250 ml logged · 250 ml · 1 drink today")
    );
    click(&mut rt, "button", "Undo");
    let w = rt.state.reopened();
    assert_eq!(w.drinks_today, 0, "Undo removed the drink it offered");
    assert_eq!(text_of(&rt, "water/header/count").as_deref(), Some("0"));
    assert_eq!(
        toast(&rt).as_deref(),
        Some("Drink undone · No drinks logged today")
    );
}

#[test]
fn a_second_press_while_a_log_is_out_logs_nothing_more() {
    let now = at(17, 10, 0);
    let mut app = fresh("busy", now);
    app.hold = true;
    let mut rt = window(app);
    let name = "Log Glass, 250 ml. No drinks logged today";
    rt.click_by_role("button", name);
    settle(&mut rt);
    rt.click_by_role("button", name);
    settle(&mut rt);
    assert_eq!(rt.state.sent, 1, "one request while the first is out");
    rt.state.hold = false;
    settle(&mut rt);
    assert_eq!(rt.state.reopened().drinks_today, 1);
}

#[test]
fn the_tab_logs_a_picked_amount_and_can_save_it_as_a_serving_for_the_header() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("amount", now));
    assert!(says(
        &rt,
        "Nothing logged yet today. One click on the drop in the header logs your glass (250 ml)."
    ));
    assert!(
        !shown(&rt, "button", "Save as a serving"),
        "250 ml is the Glass serving"
    );
    for _ in 0..5 {
        click(&mut rt, "button", "More");
    }
    assert_eq!(
        text_of(&rt, "water/amount/value").as_deref(),
        Some("300 ml")
    );
    assert!(shown(&rt, "button", "Save as a serving"));
    click(&mut rt, "button", "Log 300 ml");
    let w = rt.state.reopened();
    assert_eq!((w.drinks_today, w.ml_today), (1, 300));
    assert_eq!(w.drinks[0].ml, Some(300));
    assert_eq!(
        toast(&rt).as_deref(),
        Some("300 ml logged · 300 ml · 1 drink today")
    );
    assert!(shown(&rt, "listitem", "") || says(&rt, "300 ml"));

    click(&mut rt, "button", "Use this amount instead");
    let w = rt.state.reopened();
    let saved = w
        .servings
        .iter()
        .find(|s| s.ml == 300)
        .expect("a 300 ml serving");
    assert_eq!(saved.name, "300 ml serving");
    assert_eq!(w.default_serving_id, saved.id, "the header now logs it");
    assert_eq!(
        toast(&rt).as_deref(),
        Some("Header drop now logs 300 ml serving")
    );
    assert!(shown(
        &rt,
        "button",
        "Log 300 ml serving, 300 ml. 300 ml · 1 drink today"
    ));

    click(&mut rt, "button", "Bottle · 500 ml");
    assert_eq!(
        text_of(&rt, "water/amount/value").as_deref(),
        Some("500 ml")
    );
    click(&mut rt, "button", "Log 500 ml");
    let w = rt.state.reopened();
    assert_eq!(
        w.drinks[0].name.as_deref(),
        Some("Bottle"),
        "a preset logs the serving"
    );
    assert_eq!(w.ml_today, 800);
}

#[test]
fn removing_a_drink_is_reversible_and_keeps_the_same_drink() {
    let now = at(17, 10, 0);
    let mut app = fresh("remove", now);
    app.engine
        .water_log(at(17, 8, 30), work_time_core::water::WaterKind::Drank, None)
        .unwrap();
    app.engine
        .water_log(at(17, 9, 15), work_time_core::water::WaterKind::Drank, None)
        .unwrap();
    app.snapshot = app.engine.snapshot(now).unwrap();
    let ids: Vec<String> = app
        .snapshot
        .water
        .drinks
        .iter()
        .map(|d| d.id.clone())
        .collect();
    let mut rt = window(app);
    click(&mut rt, "button", "Remove Glass at 08:30");
    let w = rt.state.reopened();
    assert_eq!(w.drinks_today, 1);
    assert!(
        w.drinks.iter().all(|d| d.id != ids[1]),
        "the 08:30 drink is gone"
    );
    assert_eq!(
        toast(&rt).as_deref(),
        Some("Glass at 08:30 removed · 250 ml · 1 drink today")
    );
    assert!(!shown(&rt, "button", "Remove Glass at 08:30"));
    click(&mut rt, "button", "Undo");
    let w = rt.state.reopened();
    assert_eq!(w.drinks_today, 2);
    assert!(
        w.drinks.iter().any(|d| d.at == at(17, 8, 30)
            && d.ml == Some(250)
            && d.name.as_deref() == Some("Glass")),
        "the same drink is back: its time, amount and serving"
    );
    assert_eq!(
        toast(&rt).as_deref(),
        Some("Back in · 500 ml · 2 drinks today")
    );
    assert!(shown(&rt, "button", "Remove Glass at 08:30"));
}

#[test]
fn drinks_without_a_recorded_amount_count_but_never_add_volume() {
    let now = at(17, 10, 0);
    let mut app = fresh("unknown", now);
    app.engine
        .water_log(at(17, 8, 0), work_time_core::water::WaterKind::Drank, None)
        .unwrap();
    app.engine
        .water_log(at(17, 9, 0), work_time_core::water::WaterKind::Drank, None)
        .unwrap();
    let old = app.engine.snapshot(now).unwrap().water.drinks[1].id.clone();
    forget_amount(&app.db, &old);
    let app = App::open(app.db.clone(), now);
    let mut rt = window(app);
    assert!(
        says(&rt, "No amount"),
        "the list says so instead of guessing"
    );
    assert!(shown(&rt, "button", "Remove Drink at 08:00"));
    assert_eq!(
        text_of(&rt, "water/summary/amount").as_deref(),
        Some("250 ml")
    );
    assert_eq!(
        text_of(&rt, "water/summary/line/text").as_deref(),
        Some("2 drinks today · no target")
    );
    assert_eq!(
        text_of(&rt, "water/summary/unknown").as_deref(),
        Some("1 drink has no amount recorded, so it isn't in the total.")
    );
    assert!(
        keyed(&rt, "water/glass/unknown").is_some_and(|e| e.rect[3] > 0.0),
        "hatched band"
    );
    click(&mut rt, "button", "Remove Drink at 08:00");
    assert!(keyed(&rt, "water/summary/unknown").is_none());
    assert_eq!(rt.state.reopened().unknown_today, 0);
}

#[test]
fn a_target_is_none_drinks_or_an_amount_and_only_ever_one() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("target", now));
    assert!(says(
        &rt,
        "Without a target, Water shows what you logged and nothing to fill. If a clinician has advised you, follow that."
    ));
    assert!(
        keyed(&rt, "water/summary/bar").is_none(),
        "no bar to fill without a target"
    );
    click(&mut rt, "radio", "Drinks");
    let w = rt.state.reopened();
    assert_eq!((w.target, w.target_ml), (Some(6), None));
    assert_eq!(text_of(&rt, "water/header/count").as_deref(), Some("0/6"));
    assert_eq!(
        text_of(&rt, "water/summary/line/text").as_deref(),
        Some("0 of 6 drinks · your target")
    );
    click(&mut rt, "button", "More drinks a day");
    assert_eq!(rt.state.reopened().target, Some(7));
    click(&mut rt, "radio", "Amount");
    let w = rt.state.reopened();
    assert_eq!((w.target, w.target_ml), (None, Some(2000)));
    retype(&mut rt, "Amount a day", "1500");
    assert_eq!(rt.state.reopened().target_ml, Some(1500));
    retype(&mut rt, "Amount a day", "99999");
    assert_eq!(
        rt.state.reopened().target_ml,
        Some(10_000),
        "kept inside 250..10000"
    );
    click(
        &mut rt,
        "button",
        "Log Glass, 250 ml. 0 ml of 10 L · your target",
    );
    assert_eq!(
        text_of(&rt, "water/summary/line/text").as_deref(),
        Some("3% of your 10 L target · 1 drink")
    );
    click(&mut rt, "radio", "No target");
    let w = rt.state.reopened();
    assert_eq!((w.target, w.target_ml), (None, None));
}

#[test]
fn reminder_modes_save_their_settings_and_keep_the_details_in_place() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("modes", now));
    let height = |rt: &Runtime<App>| keyed(rt, "water/details").unwrap().rect[3];
    let first = height(&rt);
    assert_eq!(
        text_of(&rt, "water/next").as_deref(),
        Some("Next reminder at your next break.")
    );

    click(&mut rt, "radio", "On the clock");
    let w = rt.state.reopened();
    assert_eq!(
        (w.enabled, w.timed_min),
        (false, Some(60)),
        "break reminders opted out"
    );
    assert_eq!(
        text_of(&rt, "water/next").as_deref(),
        Some("Next reminder at 11:00 · in 60 min.")
    );
    assert_eq!(height(&rt), first, "Rhythm details keep their height");

    click(&mut rt, "radio", "Both");
    let w = rt.state.reopened();
    assert_eq!((w.enabled, w.timed_min), (true, Some(60)));
    assert_eq!(height(&rt), first);

    click(&mut rt, "radio", "Off");
    let w = rt.state.reopened();
    assert_eq!((w.enabled, w.timed_min), (false, None), "nothing reminds");
    assert_eq!(
        text_of(&rt, "water/next").as_deref(),
        Some("Reminders are off.")
    );
    assert!(!shown(&rt, "switch", "Only in work hours"));
    assert_eq!(height(&rt), first);
}

#[test]
fn work_hours_turn_on_at_nine_to_six_and_refuse_an_end_before_the_start() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("hours", now));
    click(&mut rt, "switch", "Only in work hours");
    let w = rt.state.reopened();
    assert_eq!((w.hours_from, w.hours_to), (Some(540), Some(1080)));
    retype(&mut rt, "From", "19:00");
    let w = rt.state.reopened();
    assert_eq!(w.hours_from, Some(540), "unchanged");
    assert_eq!(
        toast(&rt).as_deref(),
        Some("Work hours must end after they start")
    );
    retype(&mut rt, "To", "17:30");
    assert_eq!(rt.state.reopened().hours_to, Some(17 * 60 + 30));
    click(&mut rt, "switch", "Only in work hours");
    assert_eq!(rt.state.reopened().hours_from, None);
}

#[test]
fn the_water_card_at_a_break_logs_on_drank_and_nothing_on_skip() {
    let start = at(17, 9, 0);
    let mut app = fresh("nudge", start);
    app.engine.start_focus(start, None).unwrap();
    let mut t = start;
    while t < start + 25 * MIN {
        t += 10_000;
        app.engine.tick(t).unwrap();
    }
    app.engine.start_break(t).unwrap();
    app.now = t;
    app.snapshot = app.engine.snapshot(t).unwrap();
    app.shown = false;
    let mut rt = window(app);
    assert!(says(&rt, "Water?"));
    assert!(says(&rt, "A drink at this break, if you feel like it."));
    click(&mut rt, "button", "Drank Glass, 250 ml");
    let w = rt.state.reopened();
    assert_eq!((w.drinks_today, w.ml_today), (1, 250));
    assert!(w.nudge.is_none());
    assert!(!says(&rt, "Water?"), "the card leaves once answered");
    assert_eq!(rt.state.snapshot.phase, "break", "the timer is untouched");
}

#[test]
fn skip_answers_the_card_without_logging_a_drink() {
    let start = at(17, 9, 0);
    let mut app = fresh("skip", start);
    let s = work_time_core::water::WaterSettings {
        timed_min: Some(30),
        ..Default::default()
    };
    app.engine.water_settings(start, s).unwrap();
    let t = start + 31 * MIN;
    app.engine.tick(t).unwrap();
    app.now = t;
    app.snapshot = app.engine.snapshot(t).unwrap();
    let mut rt = window(app);
    assert!(
        says(&rt, "A drink now, if you feel like it."),
        "a timed card"
    );
    click(&mut rt, "button", "Skip");
    let w = rt.state.reopened();
    assert_eq!(w.drinks_today, 0);
    assert!(w.nudge.is_none());
}

#[test]
fn drinks_are_counted_on_their_local_day_and_history_reads_the_same_days() {
    let mut app = fresh("days", at(16, 22, 0));
    app.engine
        .water_log(
            at(16, 22, 30),
            work_time_core::water::WaterKind::Drank,
            None,
        )
        .unwrap();
    let now = at(17, 9, 0);
    app.now = now;
    app.engine.tick(now).unwrap();
    app.snapshot = app.engine.snapshot(now).unwrap();
    let mut rt = window(app);
    assert_eq!(
        text_of(&rt, "water/header/count").as_deref(),
        Some("0"),
        "yesterday's drink is not today's"
    );
    assert!(says(
        &rt,
        "Nothing logged yet today. One click on the drop in the header logs your glass (250 ml)."
    ));
    click(&mut rt, "button", "Log 250 ml");
    let e = Engine::open(&rt.state.db, now).unwrap();
    assert_eq!(
        e.history("2026-12-17", now).unwrap().selected.drinks_logged,
        1
    );
    assert_eq!(
        e.history("2026-12-16", now).unwrap().selected.drinks_logged,
        1
    );
}

#[test]
fn servings_are_renamed_resized_repicked_deleted_and_added_from_the_fold() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("servings", now));
    click(&mut rt, "button", "Your servings");
    retype(&mut rt, "Name of Mug", "Tea mug");
    let w = rt.state.reopened();
    assert_eq!(w.servings[1].name, "Tea mug");
    retype(&mut rt, "Amount of Tea mug", "330");
    assert_eq!(rt.state.reopened().servings[1].ml, 330);
    click(&mut rt, "radio", "Header drop logs Tea mug");
    assert_eq!(rt.state.reopened().default_serving_id, "mug");
    click(&mut rt, "button", "Delete serving Tea mug");
    let w = rt.state.reopened();
    assert!(w.servings.iter().all(|s| s.id != "mug"));
    assert_eq!(
        w.default_serving_id, "glass",
        "the header falls back to the first"
    );
    click(&mut rt, "button", "+ Add a serving");
    let w = rt.state.reopened();
    assert!(
        w.servings
            .iter()
            .any(|s| s.name == "New serving" && s.ml == 200)
    );
}

#[test]
fn the_glass_amount_and_line_move_together_and_land_at_once_with_reduced_motion() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("motion", now));
    rt.click_by_role("button", "Log 250 ml");
    let mut mid = None;
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
        let a = text_of(&rt, "water/summary/amount").unwrap_or_default();
        if a != "0 ml" && a != "250 ml" {
            mid = Some(a);
            break;
        }
    }
    assert!(mid.is_some(), "the amount counts up while the glass fills");
    settle(&mut rt);
    assert_eq!(
        text_of(&rt, "water/summary/amount").as_deref(),
        Some("250 ml")
    );

    rt.state.reduced = true;
    rt.click_by_role("button", "Log 250 ml");
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        text_of(&rt, "water/summary/amount").as_deref(),
        Some("500 ml"),
        "reduced motion lands at once"
    );
}

#[test]
fn a_change_while_water_is_hidden_is_already_there_when_it_shows() {
    let now = at(17, 10, 0);
    let mut app = fresh("hidden", now);
    app.shown = false;
    let mut rt = window(app);
    click(
        &mut rt,
        "button",
        "Log Glass, 250 ml. No drinks logged today",
    );
    rt.click_by_role("button", "Open the Water tab");
    rt.frame(1.0 / 60.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        text_of(&rt, "water/summary/amount").as_deref(),
        Some("250 ml")
    );
}

#[test]
fn reopening_the_profile_keeps_every_choice() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("reopen", now));
    click(&mut rt, "radio", "Both");
    click(&mut rt, "radio", "Drinks");
    click(&mut rt, "button", "Log Glass, 250 ml. 0 of 6 · your target");
    let db = rt.state.db.clone();
    drop(rt);
    let rt = window(App::open(db, now + MIN));
    let w = rt.state.reopened();
    assert_eq!(
        (w.enabled, w.timed_min, w.target),
        (true, Some(60), Some(6))
    );
    assert!(says(
        &rt,
        "Next reminder at 11:00, or at the first break after 11:00 · in 59 min."
    ));
    assert_eq!(text_of(&rt, "water/header/count").as_deref(), Some("1/6"));
}

#[test]
fn a_fold_opened_before_the_first_frame_stays_open() {
    let now = at(17, 10, 0);
    let mut app = fresh("first-fold", now);
    open_servings(&mut app.water);
    open_guide(&mut app.water);
    let rt = window(app);
    assert!(says(&rt, "Total water"), "the guide stayed open");
    assert!(shown(&rt, "button", "+ Add a serving") || says(&rt, "Add a serving"));
}

#[test]
fn switching_to_another_profile_starts_water_clean() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("switch", now));
    click(&mut rt, "button", "Why there's no default amount");
    assert!(says(&rt, "Total water"));
    rt.state.snapshot.profile = "Someone else".into();
    settle(&mut rt);
    assert!(!says(&rt, "Total water"), "the old profile's fold closed");
    assert!(!rt.state.water.guide_open);
}

#[test]
fn a_request_asked_before_a_profile_switch_never_lands_in_the_new_profile() {
    let now = at(17, 10, 0);
    let base = std::env::temp_dir().join(format!(
        "wt-water-switch-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let mine = base.join("profiles").join("local").join("work-time.db");
    let other = base.join("profiles").join("acct_two").join("work-time.db");
    for db in [&mine, &other] {
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    }
    let mut app = App::open(mine, now);
    app.hold = true;
    let mut rt = window(app);
    rt.click_by_role("button", "Log Glass, 250 ml. No drinks logged today");
    settle(&mut rt);
    let asked = rt
        .state
        .outbox
        .pop()
        .expect("the log is waiting for the owner");
    assert_eq!(asked.profile, "local");
    let mut next = App::open(other, now);
    assert_eq!(next.snapshot.profile, "acct_two");
    let answer = execute(&mut next.engine, now, asked);
    assert!(answer.outcome.is_none(), "the held ask was refused");
    assert!(answer.reply.result.is_err());
    assert!(
        next.reopened().drinks.is_empty(),
        "nothing was written to the profile now open"
    );
}

#[test]
fn a_rename_and_a_header_pick_asked_together_both_save() {
    let now = at(17, 10, 0);
    let mut app = fresh("servings-race", now);
    app.hold = true;
    let mut rt = window(app);
    click(&mut rt, "button", "Your servings");
    retype(&mut rt, "Name of Mug", "Tea mug");
    click(&mut rt, "radio", "Header drop logs Mug");
    assert!(
        rt.state.outbox.len() >= 2,
        "the rename and the pick are both out"
    );
    rt.state.hold = false;
    settle(&mut rt);
    let w = rt.state.reopened();
    let mug = w.servings.iter().find(|s| s.id == "mug").expect("mug");
    assert_eq!(mug.name, "Tea mug", "the rename was not lost");
    assert_eq!(w.default_serving_id, "mug", "the pick landed too");
}

#[test]
fn a_second_press_on_remove_keeps_the_one_undo() {
    let now = at(17, 10, 0);
    let mut rt = window(fresh("remove-twice", now));
    click(
        &mut rt,
        "button",
        "Log Glass, 250 ml. No drinks logged today",
    );
    rt.state.hold = true;
    click(&mut rt, "button", "Remove Glass at 10:00");
    click(&mut rt, "button", "Remove Glass at 10:00");
    assert_eq!(rt.state.sent, 2, "one log and one remove, not two removes");
    rt.state.hold = false;
    settle(&mut rt);
    let w = rt.state.reopened();
    assert_eq!(w.drinks_today, 0);
    assert_eq!(
        toast(&rt).as_deref(),
        Some("Glass at 10:00 removed · No drinks logged today")
    );
    click(&mut rt, "button", "Undo");
    assert_eq!(rt.state.reopened().drinks_today, 1, "the drink came back");
}
