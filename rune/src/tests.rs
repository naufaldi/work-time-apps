//! What a person sees and does in the window shell, driven headless through Rune's runtime.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use rune::{App, Env, Key, KeyEvent, Mods, Runtime};
use work_time_core::commands::{StartFocusArgs, TaskCreateArgs};
use work_time_core::model::Alert;
use work_time_core::profile;

use crate::app::{SIZE, spec};
use crate::engine::{Command, EngineStatus};
use crate::harness::{Fixture, MIN, T0, local, temp_dir};
use crate::wiring::{AppState, Event, NOT_CONNECTED, Surface, dispatch, poll};

fn window() -> Runtime<AppState> {
    let mut rt = App::new(spec()).headless_runtime(SIZE, Env::new(false, 2.0));
    rt.frame(0.0);
    rt
}

fn settle(rt: &mut Runtime<AppState>) {
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
}

fn press(rt: &mut Runtime<AppState>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    settle(rt);
}

fn heading(rt: &Runtime<AppState>) -> String {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("screen/title"))
        .and_then(|e| e.text)
        .unwrap_or_default()
}

#[test]
fn the_window_opens_on_today_with_all_four_surfaces_in_the_switch() {
    let rt = window();
    assert_eq!(heading(&rt), "Today");
    for surface in Surface::ALL {
        rt.find_by_role("radio", surface.label())
            .unwrap_or_else(|e| panic!("{} missing from the switch: {e:?}", surface.label()));
    }
}

#[test]
fn clicking_a_surface_in_the_switch_shows_it() {
    let mut rt = window();
    for surface in [
        Surface::History,
        Surface::Water,
        Surface::Scene,
        Surface::Today,
    ] {
        rt.click_by_role("radio", surface.label());
        settle(&mut rt);
        assert_eq!(heading(&rt), surface.label());
        assert_eq!(rt.state.surface, surface);
    }
}

#[test]
fn escape_returns_to_today_from_scene_history_and_water() {
    let mut rt = window();
    for surface in [Surface::Scene, Surface::History, Surface::Water] {
        rt.click_by_role("radio", surface.label());
        settle(&mut rt);
        press(&mut rt, Key::Escape, Mods::NONE);
        assert_eq!(heading(&rt), "Today", "Esc from {}", surface.label());
    }
}

#[test]
fn t_returns_to_today_only_from_scene() {
    let mut rt = window();
    rt.click_by_role("radio", "History");
    settle(&mut rt);
    press(&mut rt, Key::Text("t".into()), Mods::NONE);
    assert_eq!(heading(&rt), "History", "t does nothing outside Scene");

    rt.click_by_role("radio", "Scene");
    settle(&mut rt);
    press(&mut rt, Key::Text("t".into()), Mods::NONE);
    assert_eq!(heading(&rt), "Today");
}

#[test]
fn shortcuts_with_a_command_modifier_are_left_to_the_platform() {
    let mut rt = window();
    rt.click_by_role("radio", "Scene");
    settle(&mut rt);
    press(&mut rt, Key::Escape, Mods::CMD);
    assert_eq!(heading(&rt), "Scene");
}

#[test]
fn arrow_keys_move_between_surfaces_while_the_switch_has_focus() {
    let mut rt = window();
    rt.focus_by_role("radio", "Today");
    settle(&mut rt);
    press(&mut rt, Key::Right, Mods::NONE);
    assert_eq!(heading(&rt), "Scene");
    assert!(
        rt.find_by_role("radio", "Scene").unwrap().focused,
        "focus follows the selection"
    );
    press(&mut rt, Key::Left, Mods::NONE);
    press(&mut rt, Key::Left, Mods::NONE);
    assert_eq!(heading(&rt), "Water", "Left wraps from Today to Water");
}

#[test]
fn arrow_keys_do_nothing_when_the_switch_is_not_focused() {
    let mut rt = window();
    press(&mut rt, Key::Right, Mods::NONE);
    assert_eq!(heading(&rt), "Today");
}

#[test]
fn every_surface_names_the_issue_that_delivers_it_instead_of_pretending_to_work() {
    let mut rt = window();
    for (surface, issue) in [
        (Surface::Today, "NAU-424"),
        (Surface::Scene, "NAU-428"),
        (Surface::History, "NAU-425"),
        (Surface::Water, "NAU-430"),
    ] {
        rt.click_by_role("radio", surface.label());
        settle(&mut rt);
        let note = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("screen/pending"))
            .and_then(|e| e.text)
            .unwrap_or_default();
        assert!(note.contains(issue), "{}: {note}", surface.label());
    }
}

fn focused_radio(rt: &Runtime<AppState>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused && e.role == "radio")
        .and_then(|e| e.label)
}

#[test]
fn the_switch_is_one_tab_stop_on_the_selected_surface() {
    // The switch is the only focusable control until feature screens land, so Tab cycles back
    // to it; it must never walk through the other radios.
    let mut rt = window();
    press(&mut rt, Key::Tab, Mods::NONE);
    assert_eq!(focused_radio(&rt).as_deref(), Some("Today"));
    press(&mut rt, Key::Tab, Mods::NONE);
    assert_eq!(
        focused_radio(&rt).as_deref(),
        Some("Today"),
        "Tab skips unselected radios"
    );
    assert_eq!(heading(&rt), "Today");

    press(&mut rt, Key::Right, Mods::NONE);
    press(&mut rt, Key::Right, Mods::NONE);
    press(&mut rt, Key::Tab, Mods::SHIFT);
    assert_eq!(
        focused_radio(&rt).as_deref(),
        Some("History"),
        "Tab stays on the selection"
    );
    assert_eq!(heading(&rt), "History");
}

#[test]
fn arrows_after_tab_move_focus_and_selection_together() {
    let mut rt = window();
    press(&mut rt, Key::Tab, Mods::NONE);
    assert_eq!(focused_radio(&rt).as_deref(), Some("Today"));
    press(&mut rt, Key::Right, Mods::NONE);
    assert_eq!(heading(&rt), "Scene");
    assert_eq!(focused_radio(&rt).as_deref(), Some("Scene"));
    press(&mut rt, Key::Right, Mods::NONE);
    assert_eq!(heading(&rt), "History");
    assert_eq!(focused_radio(&rt).as_deref(), Some("History"));
}

#[test]
fn focus_follows_a_shortcut_back_to_today() {
    let mut rt = window();
    press(&mut rt, Key::Tab, Mods::NONE);
    press(&mut rt, Key::Right, Mods::NONE);
    press(&mut rt, Key::Right, Mods::NONE);
    assert_eq!(focused_radio(&rt).as_deref(), Some("History"));
    press(&mut rt, Key::Escape, Mods::NONE);
    assert_eq!(heading(&rt), "Today");
    assert_eq!(
        focused_radio(&rt).as_deref(),
        Some("Today"),
        "focus moves with the selection"
    );
    press(&mut rt, Key::Right, Mods::NONE);
    assert_eq!(heading(&rt), "Scene", "the next arrow steps from Today");

    press(&mut rt, Key::Text("t".into()), Mods::NONE);
    assert_eq!(focused_radio(&rt).as_deref(), Some("Today"));
}

// The engine as the window sees it. A test-only owner (`harness::Fixture`) stands in for the
// shell's timer service: a real engine on a real profile folder, on its own thread.

fn attached(base: PathBuf, fixture: &Fixture) -> Runtime<AppState> {
    let connect = fixture.connect(local(&base));
    let mut rt = App::new_with(spec(), move || {
        let mut s = AppState::default();
        s.attach(connect);
        s
    })
    .headless_runtime(SIZE, Env::new(false, 2.0));
    rt.frame(0.0);
    rt
}

fn sync(rt: &mut Runtime<AppState>, fixture: &Fixture) {
    fixture.flush();
    settle(rt);
}

fn text_of(rt: &Runtime<AppState>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text)
}

fn start_focus() -> Event {
    Event::Engine(Command::StartFocus(StartFocusArgs {
        task_id: None,
        category: None,
    }))
}

#[test]
fn the_window_shows_the_profile_the_engine_owner_opened() {
    let base = temp_dir();
    let fixture = Fixture::new(T0);
    let mut rt = attached(base.clone(), &fixture);
    sync(&mut rt, &fixture);

    let snapshot = rt
        .state
        .snapshot()
        .expect("a snapshot once the profile is open");
    assert_eq!(snapshot.phase, "idle");
    assert_eq!(snapshot.profile, "local");
    assert!(
        profile::database(&local(&base)).exists(),
        "the profile lives in its own folder"
    );
    assert_eq!(heading(&rt), "Today");
}

#[test]
fn a_focus_started_from_the_window_is_kept_in_the_profile() {
    let base = temp_dir();
    let fixture = Fixture::new(T0);
    let mut rt = attached(base.clone(), &fixture);
    sync(&mut rt, &fixture);
    dispatch(&mut rt.state, start_focus());
    sync(&mut rt, &fixture);
    assert_eq!(rt.state.snapshot().unwrap().phase, "focus");
    drop(rt);

    let reopened = Fixture::new(T0 + MIN);
    let mut rt = attached(base, &reopened);
    sync(&mut rt, &reopened);
    let snapshot = rt.state.snapshot().unwrap();
    assert_eq!(snapshot.phase, "focus", "the focus survives a relaunch");
    assert_eq!(snapshot.remaining_ms, Some(24 * MIN));
}

#[test]
fn a_refused_change_is_said_in_words_until_dismissed() {
    let base = temp_dir();
    let fixture = Fixture::new(T0);
    let mut rt = attached(base, &fixture);
    sync(&mut rt, &fixture);
    dispatch(
        &mut rt.state,
        Event::Engine(Command::TaskCreate(TaskCreateArgs {
            title: "   ".into(),
            estimate: None,
        })),
    );
    sync(&mut rt, &fixture);

    let notice = text_of(&rt, "notice/text").expect("the refusal is on screen");
    assert!(!notice.is_empty());
    rt.find_by_role("alert", &notice)
        .expect("announced to screen readers");
    rt.click_by_role("button", "Dismiss");
    settle(&mut rt);
    assert_eq!(text_of(&rt, "notice/text"), None);
    assert_eq!(rt.state.snapshot().unwrap().tasks.len(), 0);
}

#[test]
fn a_profile_that_cannot_be_opened_is_shown_as_an_error_not_an_empty_day() {
    let base = temp_dir();
    std::fs::write(base.join("profiles"), "not a folder").unwrap();
    let fixture = Fixture::new(T0);
    let mut rt = attached(base, &fixture);
    sync(&mut rt, &fixture);

    assert!(matches!(rt.state.engine, EngineStatus::Failed(_)));
    assert_eq!(heading(&rt), "Work Time couldn't open its data");
    assert!(text_of(&rt, "screen/error").is_some_and(|m| !m.is_empty()));
}

#[test]
fn without_an_engine_owner_a_change_says_the_timer_is_not_connected() {
    let mut rt = window();
    assert!(matches!(rt.state.engine, EngineStatus::Detached));
    assert!(dispatch(&mut rt.state, start_focus()));
    rt.invalidate();
    settle(&mut rt);
    assert_eq!(text_of(&rt, "notice/text").as_deref(), Some(NOT_CONNECTED));
}

#[test]
fn an_idle_tick_leaves_the_window_at_rest_and_a_running_focus_redraws_every_tick() {
    let base = temp_dir();
    let fixture = Fixture::new(T0);
    let mut rt = attached(base, &fixture);
    sync(&mut rt, &fixture);

    fixture.clock.fetch_add(1000, Ordering::SeqCst);
    fixture.tick();
    fixture.flush();
    assert!(!poll(&mut rt.state), "idle: only the clock moved");
    assert_eq!(rt.state.snapshot().unwrap().now_ms, T0 + 1000, "still kept");

    dispatch(&mut rt.state, start_focus());
    fixture.flush();
    assert!(poll(&mut rt.state));
    fixture.clock.fetch_add(1000, Ordering::SeqCst);
    fixture.tick();
    fixture.flush();
    assert!(poll(&mut rt.state), "the countdown moved");
}

#[test]
fn a_reminder_that_came_due_while_the_app_was_closed_alerts_once_through_the_owner() {
    let base = temp_dir();
    let (mut engine, _) = profile::open_profile(&local(&base), T0).unwrap();
    engine.start_focus(T0, None).unwrap();
    for now in (T0 + 1000..=T0 + 25 * MIN).step_by(1000) {
        engine.tick(now).unwrap();
    }
    assert_eq!(engine.snapshot(T0 + 25 * MIN).unwrap().phase, "focusOver");
    drop(engine);

    let fixture = Fixture::new(T0 + 31 * MIN);
    let mut rt = attached(base, &fixture);
    sync(&mut rt, &fixture);
    for _ in 0..3 {
        fixture.clock.fetch_add(1000, Ordering::SeqCst);
        fixture.tick();
    }
    sync(&mut rt, &fixture);

    let alerts = fixture.alerts();
    assert!(
        matches!(alerts.as_slice(), [Alert::Reminder { .. }]),
        "the launch reminder reaches the owner's sink once: {alerts:?}"
    );
    let snapshot = rt.state.snapshot().unwrap();
    assert_eq!((snapshot.phase, snapshot.badge), ("focusOver", true));
}
