//! What a person sees and does in the window shell, driven headless through Rune's runtime.

use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{SIZE, spec};
use crate::wiring::{AppState, Surface};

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
