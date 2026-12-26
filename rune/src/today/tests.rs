//! What a person sees and does on Today, driven headless on the real engine (in-memory SQLite,
//! a fake clock). Expected words come from the product specs and the screen copy.

use chrono::{Local, TimeZone};
use rune::memo::MemoVerifyMode;
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime};
use work_time_core::commands;
use work_time_core::engine::Engine;
use work_time_core::model::{CommandError, Snapshot, TaskView};

use super::copy::*;
use super::{Host, TodayCommand, TodayState, execute};

const MIN: i64 = 60_000;

struct App {
    engine: Engine,
    snapshot: Snapshot,
    now: i64,
    today: TodayState,
    scene_opened: u32,
    runs: Vec<TodayCommand>,
}

impl Host for App {
    fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
    fn now_ms(&self) -> i64 {
        self.now
    }
    fn today(&self) -> &TodayState {
        &self.today
    }
    fn today_mut(&mut self) -> &mut TodayState {
        &mut self.today
    }
    fn run(&mut self, command: TodayCommand) -> Result<(), CommandError> {
        self.runs.push(command.clone());
        let out = execute(&mut self.engine, self.now, &command)?;
        self.snapshot = out.snapshot;
        Ok(())
    }
    fn open_scene(&mut self) {
        self.scene_opened += 1;
    }
}

/// 2026-12-`day` `h`:`m` local time.
fn at(day: u32, h: u32, m: u32) -> i64 {
    Local
        .with_ymd_and_hms(2026, 12, day, h, m, 0)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

impl App {
    fn new(now: i64) -> App {
        let engine = Engine::open_in_memory(now).unwrap();
        let snapshot = engine.snapshot(now).unwrap();
        App {
            engine,
            snapshot,
            now,
            today: TodayState::default(),
            scene_opened: 0,
            runs: Vec::new(),
        }
    }
    fn cmd(&mut self, c: TodayCommand) {
        self.run(c).unwrap();
    }
    fn add(&mut self, title: &str, estimate: i64) -> String {
        let known: Vec<String> = self.snapshot.tasks.iter().map(|t| t.id.clone()).collect();
        self.cmd(TodayCommand::AddTask {
            title: title.into(),
            estimate,
        });
        self.snapshot
            .tasks
            .iter()
            .find(|t| !known.contains(&t.id))
            .map(|t| t.id.clone())
            .expect("added")
    }
    /// The engine read afresh, never the screen's copy.
    fn fresh(&self) -> Snapshot {
        self.engine.snapshot(self.now).unwrap()
    }
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    super::view(s, cx)
}

fn window(app: App, size: (f32, f32)) -> Runtime<App> {
    let mut rt = Runtime::new(app, view, size, Env::new(false, 1.0));
    rt.verify_memos(MemoVerifyMode::STRICT);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<App>) {
    rt.step_headless(1.0 / 60.0);
    rt.settle_all();
    rt.step_headless(1.0 / 60.0);
    rt.step_headless(1.0 / 60.0);
}

/// Moves the clock the way the root's poll does: a tick every 10 seconds.
fn advance(rt: &mut Runtime<App>, ms: i64) {
    let to = rt.state.now + ms;
    while rt.state.now < to {
        let s = &mut rt.state;
        s.now = (s.now + 10_000).min(to);
        s.snapshot = commands::tick(&mut s.engine, s.now).unwrap().snapshot;
    }
    let snapshot = rt.state.snapshot.clone();
    let now = rt.state.now;
    super::sync(&mut rt.state.today, &snapshot, now);
    settle(rt);
}

fn key(rt: &mut Runtime<App>, k: Key) {
    rt.key(KeyEvent {
        key: k,
        mods: Mods::default(),
    });
    settle(rt);
}

fn shift_tab(rt: &mut Runtime<App>) {
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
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

fn click(rt: &mut Runtime<App>, role: &str, name: &str) {
    rt.find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?} on screen: {e:?}"));
    rt.click_by_role(role, name);
    settle(rt);
}

fn shown(rt: &Runtime<App>, role: &str, name: &str) -> bool {
    rt.find_by_role(role, name).is_ok_and(|e| !e.exiting)
}

/// Every piece of text on screen, in order.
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

fn text_of(rt: &Runtime<App>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .and_then(|e| e.text)
}

fn rect_of(rt: &Runtime<App>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .unwrap_or_else(|| panic!("nothing keyed {key:?}"))
        .rect
}

fn focused_name(rt: &Runtime<App>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.accessible_name.or(e.label).or(e.key))
}

fn titles(s: &Snapshot) -> Vec<&str> {
    s.tasks.iter().map(|t| t.title.as_str()).collect()
}

fn four() -> App {
    let mut app = App::new(at(17, 9, 0));
    app.add("Draft the Q1 handover notes", 2);
    app.add("Review PR #214 feedback", 2);
    app.add("Write the weekly update", 3);
    let done = app.add("Book the dentist", 1);
    app.cmd(TodayCommand::SetDone {
        task_id: done,
        done: true,
    });
    app
}

// ---------------------------------------------------------------- words

fn task(pomodoros: i64, focus_ms: i64, partial_ms: i64) -> TaskView {
    TaskView {
        id: "t".into(),
        title: "t".into(),
        estimate: None,
        done_at: None,
        created_at: 0,
        pomodoros,
        focus_ms,
        partial_ms,
        archived_at: None,
    }
}

#[test]
fn clocks_round_up_so_zero_shows_only_at_the_deadline() {
    assert_eq!(clock(25 * MIN), "25:00");
    assert_eq!(clock(25 * MIN - 200), "25:00");
    assert_eq!(clock(1), "00:01");
    assert_eq!(clock(0), "00:00");
}

#[test]
fn effort_reads_pomodoros_minutes_and_partial_time() {
    assert_eq!(
        effort(&task(2, 60 * MIN, 10 * MIN)),
        "took 2 Pomodoros · 1h (10m partial)"
    );
    assert_eq!(
        effort(&task(0, 18 * MIN, 18 * MIN)),
        "took 0 Pomodoros · 18m (18m partial)"
    );
    assert_eq!(effort(&task(1, 32 * MIN, 0)), "took 1 Pomodoro · 32m");
    assert_eq!(effort(&task(0, 0, 0)), "not started");
}

#[test]
fn positive_sub_minute_focus_reads_as_effort_and_partial() {
    assert_eq!(
        effort(&task(0, 10_000, 10_000)),
        "took 0 Pomodoros · <1min (<1min partial)"
    );
    assert_eq!(
        effort(&task(0, 90_000, 30_000)),
        "took 0 Pomodoros · 1m (<1min partial)"
    );
    assert_eq!(
        effort(&task(0, 60_000, 60_000)),
        "took 0 Pomodoros · 1m (1m partial)"
    );
    assert_eq!(
        kept_effort(&task(0, 10_000, 10_000)),
        "Its <1min of focus stays in History as untitled."
    );
}

#[test]
fn a_delete_tells_the_person_their_recorded_time_stays() {
    assert_eq!(
        kept_effort(&task(2, 50 * MIN, 0)),
        "Its 2 Pomodoros and 50m stay in History as untitled."
    );
    assert_eq!(
        kept_effort(&task(0, 10 * MIN, 0)),
        "Its 10m of focus stays in History as untitled."
    );
    assert_eq!(kept_effort(&task(0, 0, 0)), "It has no recorded focus yet.");
}

#[test]
fn start_fresh_names_its_count_in_words() {
    assert_eq!(todo_count(1), "1 to-do");
    assert_eq!(todo_count(4), "4 to-dos");
    assert_eq!(
        fresh_note(1),
        "Start fresh archives it. Its focus time stays in History, and you can restore it from Archive."
    );
    assert_eq!(
        fresh_note(4),
        "Start fresh archives them. Their focus time stays in History, and you can restore them from Archive."
    );
}

#[test]
fn a_title_is_measured_in_characters_like_the_engine() {
    assert_eq!(title_problem(&format!("{}🍅", "a".repeat(119))), None);
    assert_eq!(
        title_problem(&"a".repeat(121)).as_deref(),
        Some("Keep the title under 120 characters.")
    );
    assert_eq!(
        title_problem("   ").as_deref(),
        Some("Give the to-do a title.")
    );
}

#[test]
fn the_focus_done_line_and_a_past_day_receipt() {
    let finish = at(16, 23, 59);
    assert_eq!(
        completion_line(Some(at(17, 10, 42))),
        "25 min complete · finished 10:42"
    );
    assert_eq!(completion_line(None), "25 min complete");
    assert_eq!(past_focus_receipt(Some(finish), finish + 59_000), None);
    assert_eq!(
        past_focus_receipt(Some(finish), finish + 60_000).as_deref(),
        Some("Yesterday · 25 min finished at 23:59")
    );
    let jan2 = Local
        .with_ymd_and_hms(2027, 1, 2, 0, 0, 0)
        .earliest()
        .unwrap()
        .timestamp_millis();
    assert_eq!(
        past_focus_receipt(Some(finish), jan2).as_deref(),
        Some("16 December 2026 · 25 min finished at 23:59")
    );
    assert_eq!(past_focus_receipt(None, finish), None);
}

#[test]
fn archive_groups_by_local_day_newest_first_with_the_year_when_it_differs() {
    let archived = |id: &str, when: i64| TaskView {
        id: id.into(),
        archived_at: Some(when),
        ..task(0, 0, 0)
    };
    let list = [
        archived("this-morning", at(17, 8, 15)),
        archived("just-after-midnight", at(17, 0, 5)),
        archived("late-last-night", at(16, 23, 55)),
        archived("monday-a", at(14, 9, 0)),
        archived("monday-b", at(14, 9, 0)),
    ];
    let view: Vec<(String, Vec<&str>)> = archive_groups(&list, at(17, 9, 30))
        .into_iter()
        .map(|g| (g.label, g.tasks.iter().map(|t| t.id.as_str()).collect()))
        .collect();
    assert_eq!(
        view,
        vec![
            ("Today".into(), vec!["this-morning", "just-after-midnight"]),
            ("Yesterday".into(), vec!["late-last-night"]),
            ("Monday, 14 Dec".into(), vec!["monday-a", "monday-b"]),
        ]
    );
    let jan4 = Local
        .with_ymd_and_hms(2027, 1, 4, 9, 0, 0)
        .earliest()
        .unwrap()
        .timestamp_millis();
    let old = [archived("old", at(28, 18, 0))];
    let labels: Vec<String> = archive_groups(&old, jan4)
        .into_iter()
        .map(|g| g.label)
        .collect();
    assert_eq!(labels, vec!["Monday, 28 Dec 2026"]);
    assert!(archive_groups(&[], jan4).is_empty());
}

// ---------------------------------------------------------------- quick add

#[test]
fn an_empty_day_asks_whats_first_and_offers_an_untitled_focus() {
    let rt = window(App::new(at(17, 9, 0)), (1100.0, 720.0));
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("What’s first today?")
    );
    assert!(shown(&rt, "button", "Start focus without a task"));
    assert!(
        !shown(&rt, "button", "Archive, 0 to-dos"),
        "no Archive link while it is empty"
    );
}

#[test]
fn adding_a_to_do_with_an_estimate_lists_it_and_says_the_timer_is_untouched() {
    let mut rt = window(four(), (1100.0, 720.0));
    rt.focus_by_role("textbox", "New to-do");
    settle(&mut rt);
    type_text(&mut rt, "Call the bank");
    click(&mut rt, "combobox", "Estimate");
    click(&mut rt, "option", "3 Pomodoros");
    rt.focus_by_role("textbox", "New to-do");
    settle(&mut rt);
    key(&mut rt, Key::Enter);

    let fresh = rt.state.fresh();
    let added = fresh
        .tasks
        .iter()
        .find(|t| t.title == "Call the bank")
        .expect("saved");
    assert_eq!(added.estimate, Some(3));
    assert!(shown(&rt, "button", "Edit Call the bank"));
    assert!(says(&rt, "Added to Today · timer untouched"));
    assert_eq!(
        rt.state.today.draft.text, "",
        "the field empties for the next one"
    );
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("4 open today")
    );
    assert!(
        says(&rt, "est 3 🍅"),
        "the next to-do keeps the chosen estimate"
    );
}

#[test]
fn a_blank_or_too_long_title_is_explained_and_nothing_is_added() {
    let mut rt = window(four(), (1100.0, 720.0));
    rt.focus_by_role("textbox", "New to-do");
    settle(&mut rt);
    key(&mut rt, Key::Enter);
    assert!(says(&rt, "Give the to-do a title."));
    type_text(&mut rt, &"x".repeat(121));
    assert!(
        !says(&rt, "Give the to-do a title."),
        "typing clears the error"
    );
    key(&mut rt, Key::Enter);
    assert!(says(&rt, "Keep the title under 120 characters."));
    assert_eq!(rt.state.fresh().tasks.len(), 4);
}

// ---------------------------------------------------------------- the timer is never reset

#[test]
fn editing_the_ledger_during_a_focus_never_resets_or_restarts_the_timer() {
    let mut app = four();
    let first = app.snapshot.tasks[0].id.clone();
    app.cmd(TodayCommand::StartFocus {
        task_id: Some(first),
    });
    let mut rt = window(app, (1100.0, 720.0));
    advance(&mut rt, 4 * MIN);
    rt.state.runs.clear();
    let before = rt.state.fresh();
    let deadline = before.deadline_ms;
    let session = before.session_id.clone();

    rt.focus_by_role("textbox", "New to-do");
    settle(&mut rt);
    type_text(&mut rt, "Call the bank");
    key(&mut rt, Key::Enter);
    click(&mut rt, "checkbox", "Done: Review PR #214 feedback");
    click(&mut rt, "button", "Edit Write the weekly update");
    type_text(&mut rt, " draft");
    key(&mut rt, Key::Enter);
    click(&mut rt, "button", "Edit Call the bank");
    click(&mut rt, "button", "Delete");
    click(&mut rt, "button", "Delete to-do");

    let after = rt.state.fresh();
    assert_eq!(after.phase, "focus");
    assert_eq!(after.deadline_ms, deadline, "same deadline");
    assert_eq!(after.session_id, session, "same focus run");
    assert!(titles(&after).contains(&"Write the weekly update draft"));
    assert!(!titles(&after).contains(&"Call the bank"));
    assert!(
        rt.state
            .runs
            .iter()
            .all(|c| !matches!(c, TodayCommand::StartFocus { .. } | TodayCommand::Finish)),
        "no ledger change asked the engine to start or finish a focus: {:?}",
        rt.state.runs
    );
    assert_eq!(text_of(&rt, "today/sub").as_deref(), Some("ends 09:25"));
}

// ---------------------------------------------------------------- Play and the active row

#[test]
fn play_starts_a_focus_on_that_to_do_and_opens_scene() {
    let mut rt = window(four(), (1100.0, 720.0));
    click(&mut rt, "button", "Start focus on Review PR #214 feedback");
    let fresh = rt.state.fresh();
    assert_eq!(fresh.phase, "focus");
    assert_eq!(fresh.task_title.as_deref(), Some("Review PR #214 feedback"));
    assert_eq!(rt.state.scene_opened, 1);
    assert_eq!(text_of(&rt, "today/headline").as_deref(), Some("In focus"));
    assert_eq!(text_of(&rt, "today/sub").as_deref(), Some("ends 09:25"));
    assert!(shown(&rt, "listitem", "") || rt.find("today/current").is_some());
    assert!(shown(&rt, "button", "Pause focus"));
    assert!(shown(&rt, "button", "Finish now, count as partial"));
    assert!(!shown(
        &rt,
        "button",
        "Start focus on Review PR #214 feedback"
    ));
}

#[test]
fn in_focus_tracks_the_selected_tasks_saved_estimate_even_with_duplicate_titles() {
    let mut app = App::new(at(17, 9, 0));
    app.add("Sketch", 2);
    let second = app.add("Sketch", 3);
    app.cmd(TodayCommand::StartFocus {
        task_id: Some(second.clone()),
    });
    let mut rt = window(app, (390.0, 844.0));
    assert!(says(&rt, "0 / 3 Pomodoros"));
    advance(&mut rt, 25 * MIN);
    rt.state.cmd(TodayCommand::StartFocus {
        task_id: Some(second),
    });
    settle(&mut rt);
    click(&mut rt, "button", "Pause focus");
    assert!(says(&rt, "1 / 3 Pomodoros"));
    assert!(shown(&rt, "label", "1 of 3 pomodoros done"));
    click(&mut rt, "button", "Start focus on Sketch");
    assert!(says(&rt, "0 / 2 Pomodoros"));
    assert!(!says(&rt, "1 / 3 Pomodoros"));
}

#[test]
fn naming_an_untitled_focus_without_an_estimate_does_not_borrow_one() {
    let mut app = App::new(at(17, 9, 0));
    app.snapshot = commands::task_create(
        &mut app.engine,
        app.now,
        commands::TaskCreateArgs {
            title: "Sketch".into(),
            estimate: None,
        },
    )
    .unwrap()
    .snapshot;
    let mut rt = window(app, (1100.0, 720.0));
    click(&mut rt, "button", "Start focus without a task");
    assert!(!says(&rt, "No estimate"));
    click(&mut rt, "button", "Start focus on Sketch");
    assert!(says(&rt, "No estimate"));
    assert!(!shown(&rt, "label", "0 of 2 pomodoros done"));
}

#[test]
fn pause_freezes_the_row_clock_and_resume_carries_on() {
    let mut app = four();
    let first = app.snapshot.tasks[0].id.clone();
    app.cmd(TodayCommand::StartFocus {
        task_id: Some(first),
    });
    let mut rt = window(app, (1100.0, 720.0));
    advance(&mut rt, 2 * MIN);
    assert!(says(&rt, "2") && rt.find_by_role("timer", "23:00 left").is_ok());
    click(&mut rt, "button", "Pause focus");
    assert_eq!(text_of(&rt, "today/sub").as_deref(), Some("Paused"));
    advance(&mut rt, 3 * MIN);
    assert!(
        rt.find_by_role("timer", "23:00 left").is_ok(),
        "paused time doesn't count down"
    );
    click(&mut rt, "button", "Resume focus");
    advance(&mut rt, MIN);
    assert!(rt.find_by_role("timer", "22:00 left").is_ok());
    assert_eq!(text_of(&rt, "today/sub").as_deref(), Some("ends 09:28"));
}

#[test]
fn finish_now_counts_the_time_as_partial() {
    let mut app = four();
    let first = app.snapshot.tasks[0].id.clone();
    app.cmd(TodayCommand::StartFocus {
        task_id: Some(first.clone()),
    });
    let mut rt = window(app, (1100.0, 720.0));
    advance(&mut rt, 10 * MIN);
    click(&mut rt, "button", "Finish now, count as partial");
    let fresh = rt.state.fresh();
    assert_ne!(fresh.phase, "focus");
    assert_eq!(
        text_of(&rt, &format!("today/effort/{first}")).as_deref(),
        Some("took 0 Pomodoros · 10m (10m partial)")
    );
}

#[test]
fn an_untitled_focus_shows_its_own_row() {
    let mut rt = window(four(), (1100.0, 720.0));
    click(&mut rt, "button", "Start focus without a task");
    assert_eq!(rt.state.scene_opened, 1);
    assert!(says(&rt, "Focus without a task"));
    assert!(says(&rt, "Play a to-do to name this focus"));
    assert!(
        !rt.find_by_role("button", "Start focus on Draft the Q1 handover notes")
            .unwrap()
            .disabled,
        "a to-do can still be played to name the focus"
    );
}

// ---------------------------------------------------------------- completion, break, next day

#[test]
fn a_finished_focus_reads_as_complete_then_offers_the_break() {
    let mut app = four();
    let first = app.snapshot.tasks[0].id.clone();
    app.cmd(TodayCommand::StartFocus {
        task_id: Some(first),
    });
    let mut rt = window(app, (1100.0, 720.0));
    advance(&mut rt, 26 * MIN);
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("25 min complete · finished 09:25")
    );
    assert_eq!(
        text_of(&rt, "today/completion-task").as_deref(),
        Some("Draft the Q1 handover notes")
    );
    assert!(says(&rt, "Extra time isn’t counted"));
    click(&mut rt, "button", "Start 5-minute break");
    assert_eq!(rt.state.fresh().phase, "break");
    assert!(rt.find_by_role("heading", "Break · 05:00 left").is_ok());
    assert!(
        rt.find_by_role("button", "Start focus on Review PR #214 feedback")
            .unwrap()
            .disabled,
        "Play waits for the break"
    );
    advance(&mut rt, 6 * MIN);
    assert!(says(&rt, "Break ended"));
}

#[test]
fn focus_follows_the_timer_when_its_control_goes_away() {
    let mut app = four();
    let first = app.snapshot.tasks[0].id.clone();
    app.cmd(TodayCommand::StartFocus {
        task_id: Some(first),
    });
    let mut rt = window(app, (1100.0, 720.0));
    click(&mut rt, "button", "Pause focus");
    click(&mut rt, "button", "Resume focus");
    assert_eq!(focused_name(&rt).as_deref(), Some("Pause focus"));
    advance(&mut rt, 26 * MIN);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Start 5-minute break"),
        "the focus ran out under the keyboard; its next step takes focus"
    );
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.fresh().phase, "break");
    assert!(
        focused_name(&rt).is_some_and(|n| n.starts_with("Break · ")),
        "starting the break focuses its heading, got {:?}",
        focused_name(&rt)
    );
    advance(&mut rt, 6 * MIN);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Start focus without a task")
    );
}

#[test]
fn start_next_focus_from_the_completion_starts_an_untitled_focus() {
    let mut app = four();
    app.cmd(TodayCommand::StartFocus { task_id: None });
    let mut rt = window(app, (1100.0, 720.0));
    advance(&mut rt, 26 * MIN);
    click(&mut rt, "button", "Start next focus");
    let fresh = rt.state.fresh();
    assert_eq!(fresh.phase, "focus");
    assert_eq!(fresh.task_id, None);
}

fn yesterday_list() -> App {
    let mut app = App::new(at(16, 15, 0));
    let a = app.add("Draft the Q1 handover notes", 2);
    app.add("Review PR #214 feedback", 2);
    app.add("Write the weekly update", 3);
    let d = app.add("Book the dentist", 1);
    app.cmd(TodayCommand::SetDone {
        task_id: d,
        done: true,
    });
    let _ = a;
    app.now = at(17, 9, 0);
    app.snapshot = commands::tick(&mut app.engine, app.now).unwrap().snapshot;
    app.add("Plan the offsite agenda", 2);
    app
}

#[test]
fn next_morning_start_fresh_archives_yesterdays_to_dos_and_undo_brings_them_back() {
    let mut rt = window(yesterday_list(), (1100.0, 720.0));
    assert!(says(&rt, "4 to-dos from before today"));
    assert!(says(&rt, " · 3 open, 1 done"));
    click(
        &mut rt,
        "button",
        "Start fresh: archive 4 to-dos from before today",
    );
    let fresh = rt.state.fresh();
    assert_eq!(titles(&fresh), vec!["Plan the offsite agenda"]);
    assert_eq!(fresh.archived.len(), 4);
    assert!(says(&rt, "Archived 4 to-dos · History kept"));
    assert!(shown(&rt, "button", "Archive, 4 to-dos"));
    assert!(!says(&rt, "4 to-dos from before today"));

    click(&mut rt, "button", "Undo");
    let fresh = rt.state.fresh();
    assert_eq!(fresh.tasks.len(), 5);
    assert!(fresh.archived.is_empty());
    assert!(!shown(&rt, "button", "Undo"));
}

#[test]
fn a_focus_that_finished_yesterday_shows_a_receipt_not_todays_completion() {
    let mut app = App::new(at(16, 23, 30));
    let id = app.add("Review PR #214 feedback", 2);
    app.cmd(TodayCommand::StartFocus { task_id: Some(id) });
    let mut rt = window(app, (1100.0, 720.0));
    advance(&mut rt, 25 * MIN + 5_000);
    rt.state.now = at(17, 9, 0);
    advance(&mut rt, 0);
    assert!(says(
        &rt,
        "Yesterday · 25 min finished at 23:55 · Review PR #214 feedback · Extra time not counted"
    ));
    assert_ne!(
        text_of(&rt, "today/headline").as_deref(),
        Some("25 min complete · finished 23:55")
    );
    click(&mut rt, "button", "Start 5-minute break");
    assert_eq!(rt.state.fresh().phase, "break");
}

// ---------------------------------------------------------------- Archive panel

fn archived_morning() -> App {
    let mut app = yesterday_list();
    let ids = app.snapshot.older_task_ids.clone();
    app.cmd(TodayCommand::Archive { task_ids: ids });
    app
}

#[test]
fn restoring_from_archive_moves_focus_to_the_next_restore_and_back_to_the_link() {
    let mut rt = window(archived_morning(), (1100.0, 720.0));
    click(&mut rt, "button", "Archive, 4 to-dos");
    assert!(
        rt.find_by_role("dialog", "Archive").is_ok() || rt.find("today/archive-dialog").is_some()
    );
    assert!(
        rt.find_by_role("heading", "Today").is_ok(),
        "grouped under the day archived"
    );
    let first = rt.state.snapshot.archived[0].title.clone();
    let second = rt.state.snapshot.archived[1].title.clone();
    click(&mut rt, "button", &format!("Restore {first}"));
    assert!(titles(&rt.state.fresh()).contains(&first.as_str()));
    assert!(says(&rt, &format!("{first} is back in Today")));
    assert_eq!(focused_name(&rt), Some(format!("Restore {second}")));
    key(&mut rt, Key::Escape);
    assert!(
        rt.find("today/archive-dialog").is_none(),
        "Escape closes the panel"
    );
    assert_eq!(focused_name(&rt), Some("Archive, 3 to-dos".into()));
}

#[test]
fn restoring_the_last_archived_to_do_says_the_archive_is_empty() {
    let mut app = yesterday_list();
    let one = app.snapshot.older_task_ids[0].clone();
    app.cmd(TodayCommand::Archive {
        task_ids: vec![one],
    });
    let mut rt = window(app, (1100.0, 900.0));
    click(&mut rt, "button", "Archive, 1 to-do");
    let title = rt.state.snapshot.archived[0].title.clone();
    click(&mut rt, "button", &format!("Restore {title}"));
    assert!(says(
        &rt,
        "Nothing archived. Restored to-dos are back in Today."
    ));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Nothing archived. Restored to-dos are back in Today."),
        "focus rests on the empty note, not lost"
    );
    click(&mut rt, "button", "Close Archive");
    assert!(!shown(&rt, "button", "Archive, 0 to-dos"));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Start focus without a task"),
        "focus lands on the phase's control once the link is gone"
    );
}

// ---------------------------------------------------------------- edit and delete

#[test]
fn renaming_saves_on_return_and_hands_focus_back_to_the_title() {
    let mut rt = window(four(), (1100.0, 720.0));
    click(&mut rt, "button", "Edit Review PR #214 feedback");
    assert!(says(&rt, "Edit to-do"));
    assert_eq!(rt.state.today.edit_draft.text, "Review PR #214 feedback");
    assert_eq!(focused_name(&rt).as_deref(), Some("Title"));
    type_text(&mut rt, " again");
    key(&mut rt, Key::Enter);
    assert!(titles(&rt.state.fresh()).contains(&"Review PR #214 feedback again"));
    assert!(!says(&rt, "Edit to-do"));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Edit Review PR #214 feedback again")
    );
}

#[test]
fn escape_cancels_an_edit_without_saving() {
    let mut rt = window(four(), (1100.0, 720.0));
    click(&mut rt, "button", "Edit Review PR #214 feedback");
    type_text(&mut rt, " nope");
    key(&mut rt, Key::Escape);
    assert!(!says(&rt, "Edit to-do"));
    assert!(titles(&rt.state.fresh()).contains(&"Review PR #214 feedback"));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Edit Review PR #214 feedback")
    );
}

const TIDY: &str = "Tidy up: choose to-dos to delete";

fn headline(rt: &Runtime<App>) -> Option<String> {
    text_of(rt, "today/headline")
}

fn click_text(rt: &mut Runtime<App>, words: &str) {
    let [x, y, w, h] = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref() == Some(words) && !e.exiting)
        .unwrap_or_else(|| panic!("no text {words:?}"))
        .rect;
    rt.pointer_down(x + w / 2.0, y + h / 2.0);
    rt.pointer_up(x + w / 2.0, y + h / 2.0);
    settle(rt);
}

/// NAU-1345: rows keep only the to-do and Play, and one to-do goes in three clicks.
#[test]
fn rows_have_no_delete_and_tidy_up_deletes_one_to_do_in_three_clicks() {
    let mut rt = window(four(), (1100.0, 720.0));
    let deletes: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.accessible_name)
        .filter(|n| n.starts_with("Delete"))
        .collect();
    assert!(deletes.is_empty(), "rows repeat Delete: {deletes:?}");
    assert!(shown(
        &rt,
        "button",
        "Start focus on Review PR #214 feedback"
    ));

    click(&mut rt, "button", TIDY);
    assert!(says(&rt, "Strike out what you no longer need."));
    assert!(!shown(
        &rt,
        "button",
        "Start focus on Review PR #214 feedback"
    ));
    click(&mut rt, "button", "Strike out Review PR #214 feedback");
    assert!(says(&rt, "1 struck out"));
    click(&mut rt, "button", "Delete 1");

    assert_eq!(
        titles(&rt.state.fresh()),
        [
            "Draft the Q1 handover notes",
            "Write the weekly update",
            "Book the dentist"
        ]
    );
    assert_eq!(headline(&rt).as_deref(), Some("2 open today"));
    assert!(says(&rt, "Deleted 1 to-do"));
    assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
    assert!(shown(
        &rt,
        "button",
        "Start focus on Draft the Q1 handover notes"
    ));
}

#[test]
fn several_marked_to_dos_open_and_done_go_together_and_unmarked_ones_stay() {
    let mut rt = window(four(), (1100.0, 720.0));
    click(&mut rt, "button", TIDY);
    click(&mut rt, "button", "Strike out Draft the Q1 handover notes");
    click(&mut rt, "button", "Strike out Write the weekly update");
    click_text(&mut rt, "Book the dentist");
    assert!(says(&rt, "3 struck out"));
    click_text(&mut rt, "Write the weekly update");
    assert!(says(&rt, "2 struck out"), "a second press unmarks");
    let asked = rt.state.runs.len();
    click(&mut rt, "button", "Delete 2");
    assert_eq!(
        titles(&rt.state.fresh()),
        ["Review PR #214 feedback", "Write the weekly update"]
    );
    assert_eq!(rt.state.runs.len(), asked + 1, "one change, not one each");
    assert_eq!(headline(&rt).as_deref(), Some("2 open today"));
}

#[test]
fn done_and_keep_all_leave_tidying_with_every_to_do_kept() {
    let mut rt = window(four(), (1100.0, 720.0));
    let before = rt.state.fresh().tasks;
    click(&mut rt, "button", TIDY);
    click(&mut rt, "button", "Done");
    assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
    click(&mut rt, "button", TIDY);
    click(&mut rt, "button", "Strike out Write the weekly update");
    click(&mut rt, "button", "Keep all");
    assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
    assert_eq!(rt.state.fresh().tasks, before);
    click(&mut rt, "button", TIDY);
    assert!(
        !shown(&rt, "button", "Delete 1"),
        "marks don't come back after Keep all"
    );
}

#[test]
fn tidying_works_from_the_keyboard_alone() {
    let mut rt = window(four(), (1100.0, 720.0));
    rt.focus_by_role("button", "Start focus without a task");
    settle(&mut rt);
    key(&mut rt, Key::Tab);
    assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
    key(&mut rt, Key::Enter);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Strike out Draft the Q1 handover notes")
    );
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Text(" ".into()));
    key(&mut rt, Key::End);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Strike out Book the dentist")
    );
    key(&mut rt, Key::Enter);
    assert!(says(&rt, "2 struck out"));
    shift_tab(&mut rt);
    assert_eq!(focused_name(&rt).as_deref(), Some("Delete 2"));
    key(&mut rt, Key::Enter);
    assert_eq!(
        titles(&rt.state.fresh()),
        ["Draft the Q1 handover notes", "Write the weekly update"]
    );
    assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
}

/// Found on Windows: a mouse delete leaves focus on Tidy up without a ring.
#[test]
fn the_keyboard_picks_up_tidying_after_the_mouse() {
    let mut rt = window(four(), (1100.0, 720.0));
    click_text(&mut rt, "Tidy up");
    click(&mut rt, "button", "Strike out Review PR #214 feedback");
    click_text(&mut rt, "Delete 1");
    assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
    key(&mut rt, Key::Enter);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Strike out Draft the Q1 handover notes")
    );
    key(&mut rt, Key::Text(" ".into()));
    assert!(says(&rt, "1 struck out"));
}

#[test]
fn tidying_protects_the_current_focus_and_keeps_recorded_time_across_reopen() {
    let db = crate::harness::temp_dir().join("work-time.db");
    let mut app = App::new(at(10, 9, 0));
    app.engine = Engine::open(&db, app.now).unwrap();
    let logged = app.add("Outline", 2);
    app.now += 1;
    app.add("Sketch", 1);
    app.now += 1;
    app.add("Review", 1);
    let mut rt = window(app, (720.0, 620.0));
    click(&mut rt, "button", "Start focus on Outline");
    let running = rt.state.fresh();
    click(&mut rt, "button", TIDY);
    assert!(says(&rt, "In the current focus, so it stays."));
    assert!(!shown(&rt, "button", "Strike out Outline"));
    assert!(shown(&rt, "button", "Pause focus"));
    click_text(&mut rt, "Outline");
    assert!(!shown(&rt, "button", "Delete 1"));
    click(&mut rt, "button", "Strike out Sketch");
    assert!(says(&rt, "No recorded focus on it."));
    click(&mut rt, "button", "Delete 1");
    assert_eq!(titles(&rt.state.fresh()), ["Outline", "Review"]);
    assert_eq!(rt.state.fresh().task_id, Some(logged));
    assert_eq!(rt.state.fresh().deadline_ms, running.deadline_ms);

    advance(&mut rt, 25 * MIN + 10_000);
    click(&mut rt, "button", TIDY);
    click(&mut rt, "button", "Strike out Outline");
    assert!(says(&rt, "1 Pomodoro and 25m stay in History as untitled."));
    click(&mut rt, "button", "Delete 1");
    assert!(says(&rt, "Deleted 1 to-do · 25m kept in History"));
    let now = rt.state.now;
    drop(rt);
    let engine = Engine::open(&db, now).unwrap();
    let reopened = engine.snapshot(now).unwrap();
    assert_eq!(titles(&reopened), ["Review"]);
    assert_eq!(reopened.today.pomodoros, 1);
    assert_eq!(reopened.today.focus_ms, 25 * MIN);
}

#[test]
fn a_mark_drops_when_its_to_do_enters_focus_or_is_deleted_elsewhere() {
    let mut rt = window(four(), (1100.0, 720.0));
    let ids: Vec<String> = rt.state.fresh().tasks.into_iter().map(|t| t.id).collect();
    click(&mut rt, "button", TIDY);
    click(&mut rt, "button", "Strike out Draft the Q1 handover notes");
    click(&mut rt, "button", "Strike out Review PR #214 feedback");
    click(&mut rt, "button", "Strike out Write the weekly update");
    let now = rt.state.now;
    rt.state
        .engine
        .start_focus(now, Some(ids[0].clone()))
        .unwrap();
    rt.state.engine.task_delete(&ids[1]).unwrap();
    advance(&mut rt, 10_000);
    assert!(says(&rt, "1 struck out"));
    click(&mut rt, "button", "Delete 1");
    assert_eq!(
        titles(&rt.state.fresh()),
        ["Draft the Q1 handover notes", "Book the dentist"]
    );
    assert_eq!(rt.state.fresh().task_id.as_deref(), Some(ids[0].as_str()));
}

#[test]
fn tidy_up_is_offered_only_when_a_to_do_can_be_deleted() {
    let mut rt = window(App::new(at(17, 9, 0)), (1100.0, 720.0));
    assert!(
        !shown(&rt, "button", TIDY),
        "an empty day has nothing to tidy"
    );
    rt.focus_by_role("textbox", "New to-do");
    settle(&mut rt);
    type_text(&mut rt, "Call the bank");
    key(&mut rt, Key::Enter);
    click(&mut rt, "button", TIDY);
    click(&mut rt, "button", "Strike out Call the bank");
    click(&mut rt, "button", "Delete 1");
    assert_eq!(headline(&rt).as_deref(), Some("What’s first today?"));
    assert!(!shown(&rt, "button", TIDY));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Start focus without a task")
    );
}

#[test]
fn deleting_asks_first_keeps_on_keep_it_and_removes_on_delete() {
    let mut app = four();
    let id = app.snapshot.tasks[1].id.clone();
    app.cmd(TodayCommand::StartFocus {
        task_id: Some(id.clone()),
    });
    let mut rt = window(app, (1100.0, 720.0));
    advance(&mut rt, 25 * MIN + 10_000);
    click(&mut rt, "button", "Start 5-minute break");
    click(&mut rt, "button", "Edit Review PR #214 feedback");
    click(&mut rt, "button", "Delete");
    assert!(says(
        &rt,
        "Delete Review PR #214 feedback? Its 1 Pomodoro and 25m stay in History as untitled."
    ));
    assert_eq!(focused_name(&rt).as_deref(), Some("Keep it"));
    click(&mut rt, "button", "Keep it");
    assert_eq!(focused_name(&rt).as_deref(), Some("Delete"));
    assert_eq!(rt.state.fresh().tasks.len(), 4);
    click(&mut rt, "button", "Delete");
    click(&mut rt, "button", "Delete to-do");
    assert!(!titles(&rt.state.fresh()).contains(&"Review PR #214 feedback"));
    assert!(!says(&rt, "Edit to-do"));
    assert_eq!(
        rt.state.fresh().phase,
        "break",
        "deleting never touches the timer"
    );
    assert!(
        focused_name(&rt).is_some_and(|n| n.starts_with("Break · ")),
        "focus lands on the break headline once the to-do is gone, got {:?}",
        focused_name(&rt)
    );
}

#[test]
fn the_to_do_in_the_current_focus_cannot_be_deleted() {
    let mut app = four();
    let id = app.snapshot.tasks[0].id.clone();
    app.cmd(TodayCommand::StartFocus { task_id: Some(id) });
    let mut rt = window(app, (1100.0, 720.0));
    click(&mut rt, "button", "Edit Draft the Q1 handover notes");
    assert!(says(
        &rt,
        "This to-do is in the current focus. Finish it or switch to-dos to delete it."
    ));
    assert!(rt.find_by_role("button", "Delete").unwrap().disabled);
}

#[test]
fn a_to_do_deleted_on_another_computer_closes_its_edit_with_a_note() {
    let mut rt = window(four(), (1100.0, 720.0));
    click(&mut rt, "button", "Edit Write the weekly update");
    let id = rt.state.snapshot.tasks[2].id.clone();
    rt.state.engine.task_delete(&id).unwrap();
    rt.state.snapshot = rt.state.fresh();
    advance(&mut rt, 0);
    assert!(!says(&rt, "Edit to-do"));
    assert!(says(&rt, "That to-do was deleted on another computer."));
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Start focus without a task"),
        "focus lands on the phase's control, not nowhere"
    );
}

#[test]
fn ticking_done_moves_a_to_do_under_done_today_and_back() {
    let mut rt = window(four(), (1100.0, 720.0));
    let done = |rt: &Runtime<App>| {
        rt.state
            .fresh()
            .tasks
            .iter()
            .find(|t| t.title == "Draft the Q1 handover notes")
            .unwrap()
            .done_at
            .is_some()
    };
    click(&mut rt, "checkbox", "Done: Draft the Q1 handover notes");
    assert!(done(&rt));
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("2 open today")
    );
    assert!(
        rt.find_by_role_in(
            "today/done",
            "checkbox",
            "Done: Draft the Q1 handover notes"
        )
        .is_ok(),
        "listed under Done today and earlier"
    );
    click(&mut rt, "checkbox", "Done: Draft the Q1 handover notes");
    assert!(!done(&rt));
    assert!(
        rt.find_by_role_in(
            "today/open",
            "checkbox",
            "Done: Draft the Q1 handover notes"
        )
        .is_ok()
    );
}

#[test]
fn checking_off_the_last_open_item_acknowledges_the_finished_list() {
    let mut app = App::new(at(17, 9, 0));
    app.add("Draft the Q1 handover notes", 2);
    app.add("Book the dentist", 1);
    let mut rt = window(app, (1100.0, 720.0));
    click(&mut rt, "checkbox", "Done: Draft the Q1 handover notes");
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("1 open today")
    );

    click(&mut rt, "checkbox", "Done: Book the dentist");
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("Nothing left open"),
        "a finished list is acknowledged instead of asking what’s first"
    );
    assert!(
        rt.find_by_role_in("today/done", "checkbox", "Done: Book the dentist")
            .is_ok(),
        "the completed row stays visible under Done"
    );
    assert!(
        shown(&rt, "textbox", "New to-do"),
        "quick add stays available on a finished list"
    );
    assert!(shown(&rt, "button", "Start focus without a task"));

    rt.focus_by_role("textbox", "New to-do");
    settle(&mut rt);
    type_text(&mut rt, "Call the bank");
    key(&mut rt, Key::Enter);
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("1 open today"),
        "adding another to-do reopens the list"
    );
    assert_eq!(rt.state.fresh().tasks.len(), 3);

    click(&mut rt, "checkbox", "Done: Book the dentist");
    assert_eq!(
        text_of(&rt, "today/headline").as_deref(),
        Some("2 open today"),
        "unchecking a completed item returns to the open count"
    );
}

// ---------------------------------------------------------------- keyboard

#[test]
fn the_titles_are_one_tab_stop_that_arrows_move_through_and_return_opens() {
    let mut rt = window(four(), (1100.0, 720.0));
    rt.focus_by_role("button", "Start focus without a task");
    settle(&mut rt);
    key(&mut rt, Key::Tab);
    assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
    key(&mut rt, Key::Tab);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Done: Draft the Q1 handover notes")
    );
    key(&mut rt, Key::Tab);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Edit Draft the Q1 handover notes")
    );
    key(&mut rt, Key::Tab);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Start focus on Draft the Q1 handover notes")
    );
    key(&mut rt, Key::Tab);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Done: Review PR #214 feedback")
    );
    key(&mut rt, Key::Tab);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Start focus on Review PR #214 feedback"),
        "Tab skips the titles that don't hold the ledger's stop"
    );
    rt.focus_by_role("button", "Edit Draft the Q1 handover notes");
    settle(&mut rt);
    key(&mut rt, Key::Down);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Edit Review PR #214 feedback")
    );
    key(&mut rt, Key::End);
    assert_eq!(focused_name(&rt).as_deref(), Some("Edit Book the dentist"));
    key(&mut rt, Key::Home);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Edit Draft the Q1 handover notes")
    );
    key(&mut rt, Key::Up);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Edit Draft the Q1 handover notes"),
        "stops at the top"
    );
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    assert!(says(&rt, "Edit to-do"));
    assert_eq!(rt.state.today.edit_draft.text, "Review PR #214 feedback");
    key(&mut rt, Key::Escape);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Edit Review PR #214 feedback")
    );
    shift_tab(&mut rt);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Done: Review PR #214 feedback"),
        "the moved Tab stop stays where the arrows left it"
    );
}

#[test]
fn a_change_from_another_computer_shows_on_its_row_and_arrows_follow_the_new_list() {
    let mut rt = window(four(), (1100.0, 720.0));
    rt.focus_by_role("button", "Edit Write the weekly update");
    settle(&mut rt);

    let now = rt.state.now;
    let s = &mut rt.state;
    let renamed = s.snapshot.tasks[0].id.clone();
    s.engine.task_rename(&renamed, "Send the notes").unwrap();
    s.engine
        .task_create(now + 1, "Call the bank", Some(1))
        .unwrap();
    s.snapshot = s.engine.snapshot(now + 1).unwrap();
    settle(&mut rt);

    assert!(says(&rt, "Send the notes"));
    assert!(!says(&rt, "Draft the Q1 handover notes"));
    key(&mut rt, Key::Down);
    assert_eq!(focused_name(&rt).as_deref(), Some("Edit Call the bank"));
    key(&mut rt, Key::Home);
    assert_eq!(focused_name(&rt).as_deref(), Some("Edit Send the notes"));
}

// ---------------------------------------------------------------- long titles

const LONG: &str = "Draft the Q1 handover notes for the Tuesday leadership review and follow up with the platform team about launch dates";

#[test]
fn a_120_character_title_stays_inside_its_row_at_desktop_and_phone_widths() {
    let longest = format!("{LONG}!!!");
    assert_eq!(
        longest.chars().count(),
        120,
        "the longest title the engine takes"
    );
    for (w, h) in [(1100.0, 1400.0), (390.0, 1800.0)] {
        let mut app = four();
        let id = app.add(&longest, 4);
        let other = app.add(LONG, 2);
        app.cmd(TodayCommand::StartFocus {
            task_id: Some(id.clone()),
        });
        let rt = window(app, (w, h));
        for t in [&id, &other] {
            let row = rect_of(&rt, &format!("today/row/{t}"));
            let title = rect_of(&rt, &format!("today/title/{t}"));
            assert!(
                row[0] >= 0.0 && row[0] + row[2] <= w + 0.5,
                "row fits the window at {w}"
            );
            assert!(
                title[0] >= row[0] && title[0] + title[2] <= row[0] + row[2] + 0.5,
                "title {title:?} inside row {row:?} at {w}"
            );
        }
        let play = rect_of(&rt, &format!("today/play/{other}"));
        assert!(play[0] + play[2] <= w, "Play stays on screen at {w}");
        let pause = rect_of(&rt, "today/pause");
        assert!(
            pause[0] + pause[2] <= w,
            "the active row's controls stay on screen at {w}"
        );
    }
}

#[test]
fn tidying_a_long_list_keeps_marks_and_the_bar_inside_and_in_reach() {
    for (w, h) in [(1100.0, 720.0), (720.0, 520.0), (390.0, 700.0)] {
        let mut app = four();
        for _ in 0..12 {
            app.now += 1;
            app.add(LONG, 2);
        }
        let last = app.snapshot.tasks[14].id.clone();
        let mut rt = window(app, (w, h));
        let trigger = rect_of(&rt, "today/tidy-up");
        assert!(trigger[0] >= 0.0 && trigger[0] + trigger[2] <= w, "at {w}");
        click(&mut rt, "button", TIDY);
        rt.focus_by_role("button", "Strike out Draft the Q1 handover notes");
        settle(&mut rt);
        for (step, k) in [Key::Down, Key::Up].into_iter().enumerate() {
            for _ in 0..15 {
                let name = focused_name(&rt).unwrap();
                let held = rt.elements().into_iter().find(|e| e.focused).unwrap().rect;
                let bar = rect_of(&rt, "today/tidy");
                assert!(
                    held[1] >= bar[1] + bar[3] && held[1] + held[3] <= h,
                    "{name} is hidden at {w}, pass {step}: {held:?} under {bar:?}"
                );
                key(&mut rt, k.clone());
            }
        }
        for _ in 0..14 {
            key(&mut rt, Key::Down);
        }
        key(&mut rt, Key::Enter);
        let row = rect_of(&rt, &format!("today/row/{last}"));
        let mark = rect_of(&rt, &format!("today/mark/{last}"));
        assert!(mark[0] >= row[0] && mark[0] + mark[2] <= row[0] + row[2] + 0.5);
        assert!(mark[2] >= 44.0 && mark[3] >= 44.0);
        for k in ["today/tidy-keep", "today/tidy-delete"] {
            let [x, y, bw, bh] = rect_of(&rt, k);
            assert!(
                x >= 0.0 && x + bw <= w && y >= 0.0 && y + bh <= h,
                "{k} stays in reach at {w}: {:?}",
                [x, y, bw, bh]
            );
        }
        assert!(
            mark[1] >= rect_of(&rt, "today/tidy")[1] + rect_of(&rt, "today/tidy")[3],
            "the bar doesn't cover the mark in hand at {w}"
        );
    }
}

#[test]
fn leaving_tidy_up_by_keyboard_brings_the_trigger_back_into_view() {
    for delete in [false, true] {
        let mut app = four();
        for _ in 0..12 {
            app.now += 1;
            app.add(LONG, 2);
        }
        let mut rt = window(app, (720.0, 520.0));
        rt.focus_by_role("button", TIDY);
        settle(&mut rt);
        key(&mut rt, Key::Enter);
        key(&mut rt, Key::End);
        if delete {
            key(&mut rt, Key::Enter);
        }
        shift_tab(&mut rt);
        assert_eq!(
            focused_name(&rt).as_deref(),
            Some(if delete { "Delete 1" } else { "Done" })
        );
        key(&mut rt, Key::Enter);
        assert_eq!(focused_name(&rt).as_deref(), Some(TIDY));
        let [_, y, _, height] = rect_of(&rt, "today/tidy-up");
        assert!(y >= 0.0 && y + height <= 520.0, "delete={delete}, y={y}");
    }
}

#[test]
fn opening_tidy_up_by_key_shows_the_first_mark_in_a_short_window() {
    let mut app = four();
    app.now = at(18, 9, 0);
    let id = app.snapshot.tasks[0].id.clone();
    app.cmd(TodayCommand::StartFocus { task_id: Some(id) });
    let mut rt = window(app, (720.0, 520.0));
    assert!(shown(
        &rt,
        "button",
        "Start fresh: archive 3 to-dos from before today"
    ));
    rt.focus_by_role("button", TIDY);
    settle(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(
        focused_name(&rt).as_deref(),
        Some("Strike out Review PR #214 feedback")
    );
    let held = rt.elements().into_iter().find(|e| e.focused).unwrap().rect;
    assert!(
        held[1] + held[3] <= 520.0,
        "the first mark is hidden: {held:?}"
    );
}
