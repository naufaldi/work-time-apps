//! What a person sees and does on History, driven headless on the real engine (SQLite, a fake
//! clock) through the same request and reply path the engine's owner uses. Expected words and
//! numbers come from US-110, US-119 and US-120; never from this module's own helpers.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use chrono::{Local, NaiveDate, TimeZone};
use rune::{AppSpec, Cx, El, Env, Key, KeyEvent, Mods, Runtime, Tx};
use work_time_core::engine::Engine;
use work_time_core::model::{HistoryEntry, HistoryWeek, Snapshot};
use work_time_core::profile;
use work_time_core::water::WaterKind;

use super::*;

const MIN: i64 = 60_000;
const STEP: i64 = 10_000;
const SIZE: (f32, f32) = (1100.0, 720.0);

/// Local wall time on 2026-12-`d` (Monday 14 … Sunday 20).
fn at(d: u32, h: u32, m: u32) -> i64 {
    on(2026, 12, d, h, m)
}

fn on(y: i32, mo: u32, d: u32, h: u32, m: u32) -> i64 {
    let naive = NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

/// Ticks like the timer service (well under the one-minute gap threshold).
fn run(e: &mut Engine, from: i64, to: i64) {
    let mut t = from + STEP;
    while t < to {
        e.tick(t).unwrap();
        t += STEP;
    }
    e.tick(to).unwrap();
}

/// A finished 25:00 focus at `start`, a 7-minute Outside cycle, then a 5-minute break.
fn pomodoro(e: &mut Engine, start: i64, task: Option<String>) {
    e.start_focus(start, task).unwrap();
    let deadline = start + 25 * MIN;
    run(e, start, deadline + 7 * MIN);
    e.start_break(deadline + 7 * MIN).unwrap();
    run(e, deadline + 7 * MIN, deadline + 13 * MIN);
}

/// A focus stopped early: "Finish now, count as partial".
fn partial(e: &mut Engine, start: i64, ms: i64) {
    e.start_focus(start, None).unwrap();
    run(e, start, start + ms);
    e.finish(start + ms).unwrap();
}

/// The engine's owner as tests play it: requests wait in `outbox` until `deliver` (or every
/// poll unless `hold`) runs them through [`execute`], exactly as the shell's funnel will.
struct App {
    engine: Engine,
    snapshot: Snapshot,
    now: i64,
    history: HistoryState,
    outbox: Vec<HistoryRequest>,
    /// Answers a test hands in directly, as if the owner had sent them.
    replies: Vec<HistoryReply>,
    hold: bool,
    /// Another surface is shown: the root stops polling History.
    hidden: bool,
    loads: u32,
}

impl Host for App {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    fn now_ms(&self) -> i64 {
        self.now
    }
    fn history(&self) -> &HistoryState {
        &self.history
    }
    fn history_mut(&mut self) -> &mut HistoryState {
        &mut self.history
    }
    fn send(&mut self, request: HistoryRequest) {
        if matches!(request, HistoryRequest::Load { .. }) {
            self.loads += 1;
        }
        self.outbox.push(request);
    }
}

impl App {
    fn new(engine: Engine, now: i64) -> App {
        let snapshot = engine.snapshot(now).unwrap();
        App {
            engine,
            snapshot,
            now,
            history: HistoryState::default(),
            outbox: Vec::new(),
            replies: Vec::new(),
            hold: false,
            hidden: false,
            loads: 0,
        }
    }
    /// Answers everything asked so far.
    fn deliver(&mut self, tx: &mut Tx) -> bool {
        let mut changed = false;
        for request in std::mem::take(&mut self.outbox) {
            let answer = execute(&mut self.engine, self.now, request);
            if let Some(outcome) = answer.outcome {
                self.snapshot = outcome.snapshot;
            }
            changed |= receive(self, answer.reply, tx);
        }
        changed
    }
    /// The day as the engine reads it afresh, never the screen's copy.
    fn fresh(&self, day: &str) -> HistoryWeek {
        self.engine.history(day, self.now).unwrap()
    }
}

/// Every window here is seeded with its state; nothing builds one from scratch.
fn unseeded<T>() -> T {
    unreachable!("seeded with with_state")
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    super::view(s, cx)
}

fn on_poll(s: &mut App, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    for reply in std::mem::take(&mut s.replies) {
        changed |= receive(s, reply, tx);
    }
    if !s.hold {
        changed |= s.deliver(tx);
    }
    if !s.hidden {
        changed |= poll(s, tx);
    }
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
        ..AppSpec::new("History", size, unseeded, view)
    };
    let mut rt = spec
        .with_state(app)
        .headless_runtime(size, Env::new(false, 1.0));
    rt.step_headless(0.0);
    settle(&mut rt);
    rt
}

fn window(app: App) -> Runtime<App> {
    window_with(app, SIZE)
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..20 {
        rt.step_headless(1.0 / 60.0);
    }
}

/// Lets `seconds` pass on the window clock, frame by frame.
fn wait(rt: &mut Runtime<App>, seconds: f64) {
    let frames = (seconds * 60.0).round() as usize;
    for _ in 0..frames {
        rt.step_headless(1.0 / 60.0);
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
        rt.step_headless(1.0 / 60.0);
    }
    settle(rt);
}

/// Focuses the field named `name`, empties it and types `words`, as a person would.
fn retype(rt: &mut Runtime<App>, name: &str, words: &str) {
    rt.focus_by_role("textbox", name);
    settle(rt);
    key(rt, Key::End);
    for _ in 0..60 {
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::default(),
        });
    }
    settle(rt);
    type_text(rt, words);
}

fn click(rt: &mut Runtime<App>, role: &str, name: &str) {
    rt.find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?} on screen: {e:?}"));
    rt.click_by_role(role, name);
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

fn name_of(rt: &Runtime<App>, key: &str) -> Option<String> {
    keyed(rt, key).and_then(|e| e.accessible_name.or(e.label))
}

fn rect_of(rt: &Runtime<App>, key: &str) -> [f32; 4] {
    keyed(rt, key)
        .unwrap_or_else(|| panic!("nothing keyed {key:?}"))
        .rect
}

fn focused_name(rt: &Runtime<App>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.accessible_name.or(e.label).or(e.key))
}

fn disabled(rt: &Runtime<App>, role: &str, name: &str) -> bool {
    rt.find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?}: {e:?}"))
        .disabled
}

fn heading(rt: &Runtime<App>) -> String {
    text_of(rt, "history/date").unwrap_or_default()
}

fn strip_totals(rt: &Runtime<App>, week: &[&str]) -> Vec<String> {
    week.iter()
        .map(|d| text_of(rt, &format!("history/day/{d}/total")).unwrap_or_default())
        .collect()
}

const WEEK_14: [&str; 7] = [
    "2026-12-14",
    "2026-12-15",
    "2026-12-16",
    "2026-12-17",
    "2026-12-18",
    "2026-12-19",
    "2026-12-20",
];

/// Monday: "Write spec" finished at 25:00 with a 7-minute Outside cycle and a break, two
/// drinks, the to-do done, then archived on Wednesday by Start fresh. Tuesday: a 40-second and
/// an 18-minute partial focus. Wednesday: nothing. Thursday (today): one untitled Pomodoro.
fn week_of_work() -> (Engine, String, i64) {
    let mut e = Engine::open_in_memory(at(14, 8, 0)).unwrap();
    let spec = e.task_create(at(14, 8, 30), "Write spec", None).unwrap();
    e.water_log(at(14, 8, 45), WaterKind::Drank, None).unwrap();
    pomodoro(&mut e, at(14, 9, 0), Some(spec.clone()));
    e.water_log(at(14, 10, 0), WaterKind::Drank, None).unwrap();
    e.task_set_done(at(14, 10, 5), &spec, true).unwrap();
    partial(&mut e, at(15, 9, 0), 40_000);
    partial(&mut e, at(15, 14, 0), 18 * MIN);
    e.tasks_archive(at(16, 9, 0), std::slice::from_ref(&spec))
        .unwrap();
    pomodoro(&mut e, at(17, 8, 0), None);
    (e, spec, at(17, 10, 0))
}

fn worked() -> (Runtime<App>, String) {
    let (e, spec, now) = week_of_work();
    (window(App::new(e, now)), spec)
}

fn monday_focus(w: &HistoryWeek) -> HistoryEntry {
    w.selected
        .entries
        .iter()
        .find(|x| x.kind == "focus")
        .cloned()
        .expect("Monday's focus")
}

// ---------------------------------------------------------------- words

#[test]
fn durations_read_like_us_119_and_never_hide_a_short_stop() {
    assert_eq!(duration(65 * MIN), "1h 5min");
    assert_eq!(duration(120 * MIN), "2h");
    assert_eq!(strip_total(Some(40_000)), "<1m");
    assert_eq!(strip_total(Some(65 * MIN)), "1h 5m");
    assert_eq!(strip_total(None), "—");
}

#[test]
fn shares_never_read_nan_or_infinity() {
    assert_eq!(share(0, 30 * MIN), "—");
    assert_eq!(share(5, 0), "—");
}

#[test]
fn weeks_run_monday_to_sunday_across_months_and_years() {
    assert_eq!(week_start_of("2026-12-20"), "2026-12-14");
    assert_eq!(week_range("2026-11-30"), "30 Nov – 6 Dec 2026");
    assert_eq!(shift_day("2024-02-28", 1), "2024-02-29");
    assert_eq!(shift_day("2026-03-01", -1), "2026-02-28");
}

#[test]
fn extra_minutes_and_categories_are_checked_in_the_engines_words() {
    assert_eq!(extra_minutes_error("7", 7), None);
    assert_eq!(extra_minutes_error(" 0 ", 7), None);
    assert_eq!(
        extra_minutes_error("8", 7).as_deref(),
        Some("Up to 7 min, the time since focus ended.")
    );
    for bad in ["", "-1", "2.5", "abc"] {
        assert_eq!(
            extra_minutes_error(bad, 7).as_deref(),
            Some("Enter whole minutes, 0 or more."),
            "{bad:?}"
        );
    }
    assert_eq!(
        category_error("  ").as_deref(),
        Some("Give the category a name.")
    );
    assert_eq!(
        category_error(&"a".repeat(41)).as_deref(),
        Some("Keep the category under 40 characters.")
    );
    assert_eq!(category_error("Deep work"), None);
    assert_eq!(extra_minutes_error("5.0", 7), None, "reads 5.0 as five");
    assert_eq!(extra_minutes_error("5e0", 7), None, "reads 5e0 as five");
    assert_eq!(whole_minutes("5.0"), Some(5));
    assert_eq!(whole_minutes("2.5"), None);
}

// ---------------------------------------------------------------- reading a week

#[test]
fn history_opens_on_today_with_the_weeks_totals_and_no_way_into_the_future() {
    let (rt, _) = worked();
    assert_eq!(heading(&rt), "Thursday, 17 December 2026");
    assert!(says(&rt, "14–20 Dec 2026"));
    assert_eq!(
        strip_totals(&rt, &WEEK_14),
        ["25m", "18m", "0m", "25m", "0m", "0m", "0m"],
        "Tuesday's 40 s partial is under a minute but its 18 min still count"
    );
    assert!(
        disabled(&rt, "button", "Next week"),
        "no week after this one"
    );
    assert!(disabled(&rt, "button", "Today"), "already on today");
    assert!(!disabled(&rt, "button", "Previous week"));
    assert!(shown(
        &rt,
        "tab",
        "Thursday 17 December, 25min focus, today"
    ));
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("You focused 25min today.")
    );
}

#[test]
fn a_past_day_shows_its_sentence_summary_totals_categories_and_timeline() {
    let (mut rt, _) = worked();
    click(&mut rt, "tab", "Monday 14 December, 25min focus");
    assert_eq!(heading(&rt), "Monday, 14 December 2026");
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("You focused 25min on Monday.")
    );
    assert_eq!(
        name_of(&rt, "history/summary/pomodoros").as_deref(),
        Some("Pomodoros: 1")
    );
    assert_eq!(
        name_of(&rt, "history/summary/tasks").as_deref(),
        Some("Tasks completed: 1")
    );
    assert_eq!(
        name_of(&rt, "history/summary/water").as_deref(),
        Some("Drinks logged: 2"),
        "drinks from days ago still count on their own day"
    );
    assert_eq!(
        name_of(&rt, "history/total/focus").as_deref(),
        Some("Total focus: 25min")
    );
    assert_eq!(
        name_of(&rt, "history/total/break").as_deref(),
        Some("Total break: 5min")
    );
    assert_eq!(
        name_of(&rt, "history/total/partial").as_deref(),
        Some("Partial: 0min")
    );
    assert_eq!(
        name_of(&rt, "history/category/focus/General").as_deref(),
        Some("General: 83%, 25min")
    );
    assert_eq!(
        name_of(&rt, "history/category/break/Break").as_deref(),
        Some("Break: 17%, 5min")
    );
    assert!(
        shown(
            &rt,
            "listitem",
            "Write spec: 09:00 → 09:25 · General · 25min · This device"
        ),
        "an archived to-do keeps its title on the day it was worked"
    );
    assert!(shown(
        &rt,
        "listitem",
        "Break: 09:32 → 09:37 · Break · 5min · This device"
    ));
    assert!(shown(&rt, "button", "Edit Write spec"));
    assert!(
        !shown(&rt, "button", "Edit Break"),
        "breaks have nothing to edit"
    );
    assert!(!disabled(&rt, "button", "Today"));
}

#[test]
fn partial_minutes_read_as_partial_and_a_short_stop_is_never_zero() {
    let (mut rt, _) = worked();
    click(&mut rt, "tab", "Tuesday 15 December, 18min focus");
    assert!(shown(
        &rt,
        "listitem",
        "Untitled focus: 09:00 → 09:00 · General · <1min · This device · partial"
    ));
    assert!(shown(
        &rt,
        "listitem",
        "Untitled focus: 14:00 → 14:18 · General · 18min · This device · partial"
    ));
    assert_eq!(
        name_of(&rt, "history/total/partial").as_deref(),
        Some("Partial: 18min")
    );
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("You focused 18min on Tuesday."),
        "partial focus still reads as focus time"
    );
    assert_eq!(
        name_of(&rt, "history/summary/pomodoros").as_deref(),
        Some("Pomodoros: 0"),
        "a Pomodoro only at 25:00"
    );
}

#[test]
fn an_empty_day_says_so_instead_of_showing_zeros_as_work() {
    let (mut rt, _) = worked();
    click(&mut rt, "tab", "Wednesday 16 December, 0min focus");
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("No focus on Wednesday.")
    );
    assert!(says(&rt, "No finished focus or breaks on this day."));
    assert_eq!(
        name_of(&rt, "history/category/break/Break").as_deref(),
        Some("Break: —, 0min")
    );
}

#[test]
fn a_today_with_no_activity_names_focus_as_the_missing_metric() {
    let now = at(17, 10, 0);
    let e = Engine::open_in_memory(at(17, 8, 0)).unwrap();
    let rt = window(App::new(e, now));
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("No focus yet today.")
    );
    assert_eq!(
        name_of(&rt, "history/summary/pomodoros").as_deref(),
        Some("Pomodoros: 0")
    );
    assert_eq!(
        name_of(&rt, "history/summary/tasks").as_deref(),
        Some("Tasks completed: 0")
    );
    assert_eq!(
        name_of(&rt, "history/summary/water").as_deref(),
        Some("Drinks logged: 0")
    );
    assert!(says(&rt, "No finished focus or breaks on this day."));
}

#[test]
fn a_drink_logged_before_any_focus_stays_counted_under_a_focus_specific_headline() {
    let now = at(17, 10, 0);
    let mut e = Engine::open_in_memory(at(17, 8, 0)).unwrap();
    e.water_log(at(17, 9, 30), WaterKind::Drank, None).unwrap();
    let rt = window(App::new(e, now));
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("No focus yet today."),
        "the headline names focus, not the drink already logged"
    );
    assert_eq!(
        name_of(&rt, "history/summary/water").as_deref(),
        Some("Drinks logged: 1")
    );
    assert_eq!(
        name_of(&rt, "history/summary/pomodoros").as_deref(),
        Some("Pomodoros: 0")
    );
    assert!(says(&rt, "No finished focus or breaks on this day."));
}

#[test]
fn week_controls_move_by_whole_weeks_and_today_comes_back() {
    let (mut rt, _) = worked();
    click(&mut rt, "button", "Previous week");
    assert_eq!(heading(&rt), "Monday, 7 December 2026");
    assert!(says(&rt, "7–13 Dec 2026"));
    assert!(!disabled(&rt, "button", "Next week"));
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("No focus on Monday.")
    );
    click(&mut rt, "button", "Next week");
    assert_eq!(heading(&rt), "Monday, 14 December 2026");
    assert!(disabled(&rt, "button", "Next week"));
    click(&mut rt, "button", "Today");
    assert_eq!(heading(&rt), "Thursday, 17 December 2026");
    assert!(disabled(&rt, "button", "Today"));
}

#[test]
fn the_week_across_new_year_reads_both_years_and_ends_at_this_week() {
    let e = Engine::open_in_memory(on(2027, 1, 1, 9, 0)).unwrap();
    let mut rt = window(App::new(e, on(2027, 1, 1, 9, 0)));
    assert_eq!(heading(&rt), "Friday, 1 January 2027");
    assert!(says(&rt, "28 Dec 2026 – 3 Jan 2027"));
    assert!(disabled(&rt, "button", "Next week"));
    click(&mut rt, "button", "Previous week");
    assert!(says(&rt, "21–27 Dec 2026"));
    assert_eq!(heading(&rt), "Monday, 21 December 2026");
}

#[test]
fn the_week_range_stays_clear_of_both_arrows() {
    fn assert_clear(rt: &Runtime<App>, range: &str) {
        let label = rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some(range))
            .unwrap_or_else(|| panic!("no {range:?} on screen"))
            .rect;
        let prev = rect_of(rt, "history/prev-week");
        let next = rect_of(rt, "history/next-week");
        let today = rect_of(rt, "history/today");
        let left = label[0] - (prev[0] + prev[2]);
        let right = next[0] - (label[0] + label[2]);
        assert!(
            left >= 8.0 && right >= 8.0,
            "{range:?} sits {left}pt and {right}pt from the arrows"
        );
        assert!(next[0] + next[2] < today[0], "Today stays past the arrows");
    }
    for size in [(1240.0, 720.0), crate::app::MIN_SIZE] {
        let now = on(2027, 1, 2, 9, 0);
        let mut rt = window_with(App::new(Engine::open_in_memory(now).unwrap(), now), size);
        assert_clear(&rt, "28 Dec 2026 – 3 Jan 2027");
        assert!(disabled(&rt, "button", "Next week"));
        assert!(disabled(&rt, "button", "Today"));
        click(&mut rt, "button", "Previous week");
        assert_clear(&rt, "21–27 Dec 2026");
        assert!(!disabled(&rt, "button", "Next week"));
        click(&mut rt, "button", "Next week");
        assert_clear(&rt, "28 Dec 2026 – 3 Jan 2027");
        assert!(disabled(&rt, "button", "Next week"));
        click(&mut rt, "button", "Today");
        assert_eq!(heading(&rt), "Saturday, 2 January 2027");
    }
}

#[test]
fn arrow_keys_home_and_end_move_through_the_days_without_wrapping() {
    let (mut rt, _) = worked();
    rt.focus_by_role("tab", "Thursday 17 December, 25min focus, today");
    settle(&mut rt);
    key(&mut rt, Key::Left);
    assert_eq!(heading(&rt), "Wednesday, 16 December 2026");
    key(&mut rt, Key::Home);
    assert_eq!(heading(&rt), "Monday, 14 December 2026");
    key(&mut rt, Key::Left);
    assert_eq!(
        heading(&rt),
        "Monday, 14 December 2026",
        "no wrap to Sunday"
    );
    key(&mut rt, Key::End);
    assert_eq!(heading(&rt), "Sunday, 20 December 2026");
    key(&mut rt, Key::Right);
    assert_eq!(
        heading(&rt),
        "Sunday, 20 December 2026",
        "no wrap to Monday"
    );
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Sunday 20 December, 0min focus"),
        "focus stays on the picked day"
    );
}

// ---------------------------------------------------------------- loading

#[test]
fn a_slow_day_shows_the_ink_only_after_200ms_and_the_week_controls_hold_still() {
    let (mut rt, _) = worked();
    let controls = ["history/prev-week", "history/next-week", "history/today"];
    let before: Vec<[f32; 4]> = controls.iter().map(|k| rect_of(&rt, k)).collect();
    let strip_before = rect_of(&rt, "history/day/2026-12-14");

    rt.state.hold = true;
    rt.click_by_role("tab", "Monday 14 December, 25min focus");
    wait(&mut rt, 0.1);
    assert_eq!(
        heading(&rt),
        "Monday, 14 December 2026",
        "the heading moves at once"
    );
    assert!(
        keyed(&rt, "history/loading").is_some(),
        "the slot holds the day's place"
    );
    assert!(
        keyed(&rt, "history/loading-art").is_none(),
        "a quick load never flashes the art"
    );
    assert_eq!(
        strip_totals(&rt, &WEEK_14)[0],
        "25m",
        "the strip keeps the week it already read"
    );

    wait(&mut rt, 0.15);
    assert!(
        keyed(&rt, "history/loading-art").is_some(),
        "slow: the ink shows"
    );
    assert!(shown(&rt, "status", "Loading this day…"));
    let during: Vec<[f32; 4]> = controls.iter().map(|k| rect_of(&rt, k)).collect();
    assert_eq!(before, during, "week controls never move while a day loads");
    assert_eq!(strip_before, rect_of(&rt, "history/day/2026-12-14"));

    rt.state.hold = false;
    settle(&mut rt);
    assert!(keyed(&rt, "history/loading-art").is_none());
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("You focused 25min on Monday.")
    );
    let after: Vec<[f32; 4]> = controls.iter().map(|k| rect_of(&rt, k)).collect();
    assert_eq!(before, after);
}

#[test]
fn a_quick_day_never_shows_the_loading_ink() {
    let (mut rt, _) = worked();
    rt.state.hold = true;
    rt.click_by_role("tab", "Tuesday 15 December, 18min focus");
    wait(&mut rt, 0.1);
    rt.state.hold = false;
    settle(&mut rt);
    wait(&mut rt, 0.3);
    assert!(keyed(&rt, "history/loading-art").is_none());
    assert_eq!(heading(&rt), "Tuesday, 15 December 2026");
}

#[test]
fn an_older_answer_or_another_profiles_week_is_never_drawn() {
    let (mut rt, _) = worked();
    rt.state.hold = true;
    click(&mut rt, "tab", "Monday 14 December, 25min focus");
    let monday = std::mem::take(&mut rt.state.outbox);
    click(&mut rt, "tab", "Tuesday 15 December, 18min focus");
    let tuesday = std::mem::take(&mut rt.state.outbox);

    // Monday's answer lands after Tuesday was asked for: it is dropped.
    rt.state.outbox = monday;
    rt.state.hold = false;
    settle(&mut rt);
    assert_eq!(heading(&rt), "Tuesday, 15 December 2026");
    assert!(
        name_of(&rt, "history/sentence").is_none(),
        "Monday's numbers never show under Tuesday"
    );
    rt.state.outbox = tuesday;
    settle(&mut rt);
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("You focused 18min on Tuesday.")
    );

    // The profile switches while a read is on its way; the old profile's answer isn't shown.
    rt.state.hold = true;
    rt.state.snapshot.profile = "someone-else".into();
    settle(&mut rt);
    assert_eq!(
        heading(&rt),
        "Thursday, 17 December 2026",
        "a new profile starts on today"
    );
    let Some(HistoryRequest::Load { seq, day }) = rt.state.outbox.pop() else {
        panic!("the new profile's day is asked for")
    };
    let old = rt.state.engine.history(&day, rt.state.now).unwrap();
    assert_ne!(old.profile, "someone-else");
    rt.state.replies.push(HistoryReply::Week {
        seq,
        result: Ok(Box::new(old)),
    });
    settle(&mut rt);
    assert!(
        name_of(&rt, "history/sentence").is_none(),
        "another profile's numbers are never drawn"
    );
    assert!(keyed(&rt, "history/loading").is_some());
    assert!(
        matches!(rt.state.outbox.last(), Some(HistoryRequest::Load { .. })),
        "a week from the wrong profile is asked for again, not waited on forever"
    );
}

#[test]
fn a_failed_day_is_not_shown_over_the_next_day_picked() {
    let (mut rt, _) = worked();
    rt.state.hold = true;
    click(&mut rt, "tab", "Monday 14 December, 25min focus");
    let Some(HistoryRequest::Load { seq, .. }) = rt.state.outbox.pop() else {
        panic!("a load")
    };
    rt.state.replies.push(HistoryReply::Week {
        seq,
        result: Err("storage error: disk I/O error".into()),
    });
    settle(&mut rt);
    let alert = "Couldn’t load this day. storage error: disk I/O error";
    assert!(shown(&rt, "alert", alert));
    click(&mut rt, "tab", "Tuesday 15 December, 18min focus");
    assert!(
        !shown(&rt, "alert", alert),
        "Monday's failure isn't Tuesday's"
    );
    wait(&mut rt, 0.3);
    assert!(keyed(&rt, "history/loading-art").is_some());
}

#[test]
fn a_late_answer_while_hidden_reads_nothing_and_showing_again_reads_afresh() {
    let (mut rt, _) = worked();
    rt.state.hold = true;
    click(&mut rt, "tab", "Tuesday 15 December, 18min focus");
    rt.state.hidden = true;
    hide(&mut rt.state.history);
    let loads = rt.state.loads;
    rt.state.hold = false;
    settle(&mut rt);
    assert_eq!(
        rt.state.loads, loads,
        "nothing is read while History is hidden"
    );
    assert!(rt.state.outbox.is_empty());

    rt.state.hidden = false;
    settle(&mut rt);
    assert_eq!(
        rt.state.loads,
        loads + 1,
        "showing History again reads the day"
    );
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("You focused 18min on Tuesday.")
    );
}

#[test]
fn a_failed_load_says_so_and_offers_no_numbers() {
    let (mut rt, _) = worked();
    rt.state.hold = true;
    click(&mut rt, "tab", "Monday 14 December, 25min focus");
    let Some(HistoryRequest::Load { seq, .. }) = rt.state.outbox.pop() else {
        panic!("a load")
    };
    rt.state.replies.push(HistoryReply::Week {
        seq,
        result: Err("storage error: disk I/O error".into()),
    });
    settle(&mut rt);
    assert!(
        keyed(&rt, "history/loading").is_none(),
        "no endless loading"
    );
    assert!(name_of(&rt, "history/sentence").is_none());
}

// ---------------------------------------------------------------- edits

fn open_monday_edit(rt: &mut Runtime<App>) {
    click(rt, "tab", "Monday 14 December, 25min focus");
    click(rt, "button", "Edit Write spec");
    assert!(says(rt, "Edit this focus"));
    assert_eq!(
        text_of(rt, "history/edit-description").as_deref(),
        Some("Write spec · 09:00 → 09:25 · 25min · This device")
    );
}

#[test]
fn extra_focus_saves_into_the_engine_and_the_day_adds_minutes_not_a_pomodoro() {
    let (mut rt, _) = worked();
    open_monday_edit(&mut rt);
    assert!(says(&rt, "of 7 min"));
    retype(&mut rt, "Extra focus minutes", "5");
    click(&mut rt, "button", "Save minutes");

    let fresh = rt.state.fresh("2026-12-14");
    let f = monday_focus(&fresh);
    assert_eq!((f.extra_min, f.counted_ms), (5, 30 * MIN), "saved");
    assert_eq!(
        (fresh.selected.focus_ms, fresh.selected.pomodoros),
        (30 * MIN, 1)
    );
    assert_eq!(rt.state.history.minutes_draft.text, "5", "the draft stays");
    click(&mut rt, "button", "Done");
    assert!(shown(
        &rt,
        "listitem",
        "Write spec: 09:00 → 09:25 · General · 30min · This device · +5min edited"
    ));
    assert_eq!(
        name_of(&rt, "history/total/focus").as_deref(),
        Some("Total focus: 30min")
    );
    assert_eq!(
        name_of(&rt, "history/summary/pomodoros").as_deref(),
        Some("Pomodoros: 1")
    );
}

#[test]
fn too_many_extra_minutes_are_refused_and_nothing_is_written() {
    let (mut rt, _) = worked();
    open_monday_edit(&mut rt);
    retype(&mut rt, "Extra focus minutes", "9");
    click(&mut rt, "button", "Save minutes");
    assert!(shown(
        &rt,
        "alert",
        "Up to 7 min, the time since focus ended."
    ));
    assert_eq!(monday_focus(&rt.state.fresh("2026-12-14")).extra_min, 0);
    rt.focus_by_role("textbox", "Extra focus minutes");
    settle(&mut rt);
    type_text(&mut rt, "0");
    assert!(
        !shown(&rt, "alert", "Up to 7 min, the time since focus ended."),
        "typing clears it"
    );
}

#[test]
fn a_category_is_saved_suggested_and_shown_in_the_breakdown() {
    let (mut rt, _) = worked();
    open_monday_edit(&mut rt);
    retype(&mut rt, "Category", "   ");
    click(&mut rt, "button", "Save category");
    assert!(shown(&rt, "alert", "Give the category a name."));

    retype(&mut rt, "Category", "Deep work");
    key(&mut rt, Key::Enter);
    let fresh = rt.state.fresh("2026-12-14");
    assert_eq!(monday_focus(&fresh).category, "Deep work", "saved");
    assert_eq!(
        name_of(&rt, "history/category/focus/Deep work").as_deref(),
        Some("Deep work: 83%, 25min")
    );
    assert!(shown(&rt, "button", "Deep work"), "now a suggestion");
    click(&mut rt, "button", "General");
    assert_eq!(rt.state.history.category_draft.text, "General");
}

#[test]
fn linking_moves_the_session_and_an_archived_to_do_stays_listed_as_current() {
    let (mut rt, spec) = worked();
    open_monday_edit(&mut rt);
    click(&mut rt, "combobox", "To-do");
    assert!(shown(&rt, "option", "Write spec"), "archived, still listed");
    click(&mut rt, "option", "Untitled");

    let fresh = rt.state.fresh("2026-12-14");
    assert_eq!(monday_focus(&fresh).task_id, None, "saved as untitled");
    assert_eq!(fresh.selected.pomodoros, 1, "the day's totals never change");
    assert_eq!(
        text_of(&rt, "history/edit-description").as_deref(),
        Some("Untitled focus · 09:00 → 09:25 · 25min · This device")
    );

    click(&mut rt, "combobox", "To-do");
    assert!(
        !shown(&rt, "option", "Write spec"),
        "once moved off, an archived to-do isn't offered"
    );
    key(&mut rt, Key::Escape);
    key(&mut rt, Key::Escape);
    assert!(shown(&rt, "button", "Edit Untitled focus"));
    let _ = spec;
}

#[test]
fn an_engine_refusal_shows_in_the_dialog_and_changes_nothing() {
    let (e, _, now) = week_of_work();
    let mut app = App::new(e, now);
    let doc = app.engine.task_create(now, "Read docs", None).unwrap();
    app.snapshot = app.engine.snapshot(now).unwrap();
    let mut rt = window(app);
    open_monday_edit(&mut rt);
    // Deleted on another computer while the picker still lists it.
    rt.state.engine.task_delete(&doc).unwrap();
    click(&mut rt, "combobox", "To-do");
    click(&mut rt, "option", "Read docs");
    assert!(shown(&rt, "alert", "That to-do no longer exists."));
    let fresh = rt.state.fresh("2026-12-14");
    assert!(
        monday_focus(&fresh).task_id.is_some(),
        "still on Write spec"
    );
}

#[test]
fn escape_and_done_close_the_dialog_and_focus_returns_to_its_edit() {
    let (mut rt, _) = worked();
    open_monday_edit(&mut rt);
    key(&mut rt, Key::Escape);
    assert!(!says(&rt, "Edit this focus"));
    assert_eq!(focused_name(&rt).as_deref(), Some("Edit Write spec"));
    click(&mut rt, "button", "Edit Write spec");
    click(&mut rt, "button", "Done");
    assert!(!says(&rt, "Edit this focus"));
    assert_eq!(focused_name(&rt).as_deref(), Some("Edit Write spec"));
}

#[test]
fn a_change_made_elsewhere_moves_untouched_drafts_and_hiding_closes_the_dialog() {
    let (mut rt, _) = worked();
    open_monday_edit(&mut rt);
    let id = monday_focus(&rt.state.fresh("2026-12-14")).id;
    let now = rt.state.now;
    rt.state.engine.set_session_category(&id, "Synced").unwrap();
    rt.state.snapshot = rt.state.engine.snapshot(now).unwrap();
    rt.state.history.reload += 1;
    settle(&mut rt);
    assert_eq!(rt.state.history.category_draft.text, "Synced");

    hide(&mut rt.state.history);
    settle(&mut rt);
    assert!(!says(&rt, "Edit this focus"));
}

#[test]
fn finished_work_elsewhere_reloads_the_day() {
    let (mut rt, _) = worked();
    let now = at(17, 10, 0);
    pomodoro(&mut rt.state.engine, now, None);
    rt.state.now = now + 40 * MIN;
    rt.state.snapshot = rt.state.engine.snapshot(rt.state.now).unwrap();
    settle(&mut rt);
    assert_eq!(
        name_of(&rt, "history/sentence").as_deref(),
        Some("You focused 50min today.")
    );
}

// ---------------------------------------------------------------- isolated real profile

/// The engine's owner on its own thread over a real profile folder, as the shell's timer
/// service runs it: History only ever talks to it through requests and replies.
struct Threaded {
    snapshot: Snapshot,
    now: i64,
    history: HistoryState,
    to_owner: Sender<HistoryRequest>,
    from_owner: Receiver<(HistoryReply, Option<Snapshot>)>,
}

impl Host for Threaded {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    fn now_ms(&self) -> i64 {
        self.now
    }
    fn history(&self) -> &HistoryState {
        &self.history
    }
    fn history_mut(&mut self) -> &mut HistoryState {
        &mut self.history
    }
    fn send(&mut self, request: HistoryRequest) {
        self.to_owner.send(request).unwrap();
    }
}

fn threaded_view(s: &Threaded, cx: &mut Cx<Threaded>) -> El {
    super::view(s, cx)
}

fn threaded_poll(s: &mut Threaded, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    while let Ok((reply, snapshot)) = s.from_owner.try_recv() {
        if let Some(next) = snapshot {
            s.snapshot = next;
        }
        changed |= receive(s, reply, tx);
    }
    changed |= poll(s, tx);
    tx.request_poll();
    changed
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("work-time-history-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn edits_through_the_owner_land_in_the_profile_on_disk() {
    let base = temp_dir();
    let dir = profile::local_profile(&base);
    let t0 = at(14, 8, 0);
    let (mut engine, _) = profile::open_profile(&dir, t0).unwrap();
    let spec = engine.task_create(t0, "Write spec", None).unwrap();
    pomodoro(&mut engine, at(14, 9, 0), Some(spec));
    let now = at(14, 11, 0);
    let snapshot = engine.snapshot(now).unwrap();
    drop(engine);

    let (to_owner, requests) = channel::<HistoryRequest>();
    let (replies, from_owner) = channel();
    let owner_dir = dir.clone();
    let owner = std::thread::spawn(move || {
        let (mut engine, _) = profile::open_profile(&owner_dir, now).unwrap();
        for request in requests {
            std::thread::sleep(std::time::Duration::from_millis(30));
            let answer = execute(&mut engine, now, request);
            let snapshot = answer.outcome.map(|o| o.snapshot);
            if replies.send((answer.reply, snapshot)).is_err() {
                break;
            }
        }
    });

    let app = Threaded {
        snapshot,
        now,
        history: HistoryState::default(),
        to_owner,
        from_owner,
    };
    let spec = AppSpec {
        poll: Some(threaded_poll),
        fonts: wt_ui::typography::FONTS,
        families: wt_ui::typography::FAMILIES,
        ..AppSpec::new("History", SIZE, unseeded, threaded_view)
    };
    let mut rt = spec
        .with_state(app)
        .headless_runtime(SIZE, Env::new(false, 1.0));
    let until =
        |rt: &mut Runtime<Threaded>, what: &str, done: &dyn Fn(&Runtime<Threaded>) -> bool| {
            for _ in 0..600 {
                rt.step_headless(1.0 / 60.0);
                std::thread::sleep(std::time::Duration::from_millis(2));
                if done(rt) {
                    return;
                }
            }
            panic!("never saw {what}");
        };
    until(&mut rt, "Monday", &|rt| {
        rt.find_by_role("button", "Edit Write spec").is_ok()
    });
    rt.click_by_role("button", "Edit Write spec");
    until(&mut rt, "the dialog", &|rt| {
        rt.find_by_role("textbox", "Extra focus minutes").is_ok()
    });
    rt.focus_by_role("textbox", "Extra focus minutes");
    rt.step_headless(1.0 / 60.0);
    rt.key(KeyEvent {
        key: Key::End,
        mods: Mods::default(),
    });
    rt.key(KeyEvent {
        key: Key::Backspace,
        mods: Mods::default(),
    });
    rt.key(KeyEvent {
        key: Key::Text("6".into()),
        mods: Mods::default(),
    });
    rt.step_headless(1.0 / 60.0);
    rt.click_by_role("button", "Save minutes");
    until(&mut rt, "the save to finish", &|rt| {
        rt.state
            .history
            .edit
            .as_ref()
            .is_some_and(|e| e.busy.is_none())
            && rt.state.history.load_seq.is_none()
    });
    rt.click_by_role("button", "Done");
    until(&mut rt, "the saved minutes", &|rt| {
        rt.find_by_role(
            "listitem",
            "Write spec: 09:00 → 09:25 · General · 31min · This device · +6min edited",
        )
        .is_ok()
    });
    drop(rt);
    owner.join().unwrap();

    // Reopen the profile from disk, as the next launch would.
    let (engine, _) = profile::open_profile(&dir, now).unwrap();
    let w = engine.history("2026-12-14", now).unwrap();
    let f = monday_focus(&w);
    assert_eq!((f.extra_min, f.counted_ms), (6, 31 * MIN));
    assert_eq!((w.selected.focus_ms, w.selected.pomodoros), (31 * MIN, 1));
    let _ = std::fs::remove_dir_all(&base);
}
