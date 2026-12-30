//! The whole app as a person meets it: the real composition over the shell's one timer, on a
//! temp profile with a test clock, driven headless through Rune's runtime. Expected words come
//! from the product specs and the app's own copy.

use std::sync::atomic::Ordering;

use rune::{Key, KeyEvent, Mods, Runtime, Tx};
use work_time_core::commands::{StartFocusArgs, TaskCreateArgs};
use work_time_core::export::ExportFormat;
use work_time_core::profile;
use wt_shell::{Host as _, Published};

use crate::account::{Outcome, Request};
use crate::engine::{Command, EngineStatus};
use crate::harness::{MIN, Rig, T0, local, temp_dir};
use crate::wiring::{AppState, Event, Surface, dispatch};

fn settle(rt: &mut Runtime<AppState>) {
    for _ in 0..20 {
        rt.step_headless(1.0 / 60.0);
    }
}

fn press(rig: &mut Rig, key: Key, mods: Mods) {
    rig.rt.key(KeyEvent { key, mods });
    rig.sync();
}

fn type_text(rig: &mut Rig, s: &str) {
    for ch in s.chars() {
        rig.rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::default(),
        });
        rig.rt.step_headless(1.0 / 60.0);
    }
    settle(&mut rig.rt);
}

fn click(rig: &mut Rig, role: &str, name: &str) {
    rig.rt
        .find_by_role(role, name)
        .unwrap_or_else(|e| panic!("no {role} {name:?} on screen: {e:?}"));
    rig.rt.click_by_role(role, name);
    rig.sync();
}

fn shown(rt: &Runtime<AppState>, role: &str, name: &str) -> bool {
    rt.find_by_role(role, name).is_ok_and(|e| !e.exiting)
}

fn says(rt: &Runtime<AppState>, words: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.0)
        .filter_map(|e| e.text)
        .any(|t| t == words)
}

fn text_of(rt: &Runtime<AppState>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .and_then(|e| e.text)
}

/// Something on screen is named `value` for assistive technology.
fn named(rt: &Runtime<AppState>, value: &str) -> bool {
    rt.elements()
        .into_iter()
        .any(|e| !e.exiting && e.label.as_deref() == Some(value))
}

/// How many clocks on screen read `value`.
fn clocks(rt: &Runtime<AppState>, value: &str) -> usize {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.role == "label" && e.label.as_deref() == Some(value))
        .count()
}

/// The accessible name of the control holding keyboard focus.
fn focused_control(rt: &Runtime<AppState>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.focused)
        .and_then(|e| e.accessible_name)
}

/// Any visible text on screen contains `fragment`.
fn mentions(rt: &Runtime<AppState>, fragment: &str) -> bool {
    rt.elements()
        .into_iter()
        .filter(|e| !e.exiting && e.opacity > 0.0)
        .filter_map(|e| e.text)
        .any(|t| t.contains(fragment))
}

/// The accessibility node with `role` and accessible `name`/`label`.
fn a11y_role(rt: &Runtime<AppState>, role: &str, name: &str) -> Option<rune::rune_json::Value> {
    fn walk(v: &rune::rune_json::Value, role: &str, name: &str) -> Option<rune::rune_json::Value> {
        if v["role"] == role && (v["name"] == name || v["label"] == name) {
            return Some(v.clone());
        }
        v["children"]
            .as_array()?
            .iter()
            .find_map(|c| walk(c, role, name))
    }
    walk(&rt.accessibility_json(), role, name)
}

fn has_a11y_state(node: &rune::rune_json::Value, state: &str) -> bool {
    node["states"]
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s == state))
}

#[test]
fn activity_review_keeps_a_game_inside_focus_separate_and_stops_when_paused() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    click(&mut rig, "radio", "Activity");
    assert!(says(&rig.rt, "Tracking is off"));
    click(&mut rig, "button", "Enable tracking");
    rig.advance(10 * MIN);
    click(&mut rig, "button", "Pause tracking");
    rig.advance(15 * MIN);
    assert!(says(&rig.rt, "10 min active"));
    assert!(says(&rig.rt, "25 min focus"));
    assert!(says(&rig.rt, "1 Pomodoro"));
    assert!(
        says(&rig.rt, "Minecraft · 10 min"),
        "the default breakdown leads with summed time by app"
    );
    assert!(!says(&rig.rt, "Games · 10 min"));
    click(&mut rig, "button", "By category");
    assert!(says(&rig.rt, "Games · 10 min"));
    click(&mut rig, "button", "Edit Minecraft");
    assert!(says(&rig.rt, "APPLY TO"));
    assert!(says(&rig.rt, "CATEGORY"));
    assert!(says(&rig.rt, "Current: Games"));
    assert!(says(
        &rig.rt,
        "Changes only this time range. Choose All weeks for this app to set a default."
    ));
    click(&mut rig, "button", "All weeks for this app");
    assert!(says(
        &rig.rt,
        "Changes every recorded week for Minecraft. One-off range edits still win."
    ));
    click(&mut rig, "button", "This range");
    assert!(says(
        &rig.rt,
        "Changes only this time range. Choose All weeks for this app to set a default."
    ));
    click(&mut rig, "button", "Learning");
    assert!(says(&rig.rt, "Learning · 10 min"));
    assert!(!says(&rig.rt, "Games · 10 min"));
    assert!(says(&rig.rt, "10 min active"));
    click(&mut rig, "button", "By app");
    assert!(says(&rig.rt, "Minecraft · 10 min"));
    click(&mut rig, "button", "Edit Minecraft");
    assert!(says(&rig.rt, "Current: Learning"));
}

#[test]
fn today_opens_activity_in_one_action_without_enabling_tracking() {
    let mut rig = launch();
    click(&mut rig, "radio", "Activity");
    assert_eq!(region(&rig.rt).as_deref(), Some("Activity"));
    assert!(has_a11y_state(
        &a11y_role(&rig.rt, "radio-button", "Activity").expect("Activity radio node"),
        "checked"
    ));
    assert!(says(&rig.rt, "Tracking is off"));
    assert!(says(
        &rig.rt,
        "Turn it on to see which apps held your attention this week, and how much time you spent in each."
    ));
    assert!(says(
        &rig.rt,
        "Kept on this device only: once a minute, Work Time notes the foreground app name and idle time — never window titles, sites, or keystrokes. Nothing is uploaded."
    ));
    assert!(shown(&rig.rt, "button", "Enable tracking"));
    assert!(
        !says(&rig.rt, "0 min active"),
        "tracking off must not lead with an empty accounting ledger"
    );
    assert!(
        !mentions(&rig.rt, "next minute"),
        "tracking off must not promise minutes appearing next minute"
    );
    assert_eq!(
        fresh(&rig).phase,
        "idle",
        "opening Activity never starts a focus"
    );
    assert!(has_a11y_state(
        &a11y_role(&rig.rt, "button", "Next week").expect("Next week control"),
        "disabled"
    ));
    click(&mut rig, "button", "Previous week");
    assert_eq!(region(&rig.rt).as_deref(), Some("Activity"));
    assert!(says(&rig.rt, "Tracking is off"));
    assert!(
        !has_a11y_state(
            &a11y_role(&rig.rt, "button", "Next week").expect("Next week control"),
            "disabled"
        ),
        "an empty off week keeps the way back to saved weeks"
    );
    click(&mut rig, "button", "Next week");
    assert_eq!(region(&rig.rt).as_deref(), Some("Activity"));
    assert!(shown(&rig.rt, "button", "Enable tracking"));
}

#[test]
fn activity_past_week_does_not_promise_new_minutes() {
    let mut rig = launch();
    click(&mut rig, "radio", "Activity");
    click(&mut rig, "button", "Enable tracking");
    rig.advance(MIN);
    assert!(says(&rig.rt, "1 min active"));
    click(&mut rig, "button", "Previous week");
    assert!(says(&rig.rt, "0 min active"));
    assert!(says(&rig.rt, "No app minutes were recorded for this week."));
    assert!(!mentions(&rig.rt, "next minute"));
    assert!(says(
        &rig.rt,
        "Not tracked is time that week before tracking started or while Work Time wasn’t open."
    ));
    click(&mut rig, "button", "Next week");
    assert!(says(&rig.rt, "1 min active"));
}

#[test]
fn activity_tracking_on_with_no_minutes_yet_explains_sampling_and_separate_focus() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    rig.advance(25 * MIN);
    click(&mut rig, "radio", "Activity");
    click(&mut rig, "button", "Enable tracking");
    assert!(says(&rig.rt, "Tracking on"));
    assert!(says(&rig.rt, "0 min active"));
    assert!(says(&rig.rt, "25 min focus"));
    assert!(says(&rig.rt, "1 Pomodoro"));
    assert!(says(
        &rig.rt,
        "No app minutes yet. The first appears after the next minute ends."
    ));
    assert!(says(
        &rig.rt,
        "Once a minute, Work Time notes the foreground app and idle time. Only the app in front counts — apps open in the background add no minutes. Kept on this device; no titles, sites, or keystrokes are saved."
    ));
    assert!(says(
        &rig.rt,
        "Focus is separate from app time and never added to active time."
    ));
    assert!(mentions(&rig.rt, "Not tracked "));
    assert!(says(
        &rig.rt,
        "Not tracked is time this week before tracking started or while Work Time wasn’t open."
    ));
    assert!(
        has_a11y_state(
            &a11y_role(&rig.rt, "button", "By category").expect("By category control"),
            "disabled"
        ),
        "nothing to break down while there are no app minutes"
    );
    assert!(has_a11y_state(
        &a11y_role(&rig.rt, "button", "Next week").expect("Next week control"),
        "disabled"
    ));
    assert!(!has_a11y_state(
        &a11y_role(&rig.rt, "button", "Previous week").expect("Previous week control"),
        "disabled"
    ));
}

#[test]
fn activity_pause_resume_and_turn_off_show_state_and_keep_records() {
    let mut rig = launch();
    click(&mut rig, "radio", "Activity");
    click(&mut rig, "button", "Enable tracking");
    rig.advance(2 * MIN);
    assert!(says(&rig.rt, "Tracking on"));
    assert!(says(&rig.rt, "2 min active"));
    click(&mut rig, "button", "Pause tracking");
    assert!(says(&rig.rt, "Tracking paused"));
    assert!(says(
        &rig.rt,
        "Only the paused time is being saved. Resume to record the foreground app again; minutes already saved stay here."
    ));
    rig.advance(3 * MIN);
    assert!(says(&rig.rt, "2 min active"));
    click(&mut rig, "button", "Resume tracking");
    assert!(says(&rig.rt, "Tracking on"));
    rig.advance(MIN);
    assert!(says(&rig.rt, "3 min active"));
    click(&mut rig, "button", "Turn off");
    assert!(says(&rig.rt, "Tracking is off"));
    assert!(says(
        &rig.rt,
        "Past tracked minutes stay here. Turn tracking on to record new minutes on this device."
    ));
    assert!(says(&rig.rt, "3 min active"));
    assert!(
        says(&rig.rt, "Minecraft · 3 min"),
        "time by app stays summed across separate stretches"
    );
    click(&mut rig, "button", "By category");
    assert!(says(&rig.rt, "Games · 3 min"));
    assert!(
        rig.rt.elements().into_iter().any(|e| {
            !e.exiting
                && e.role == "button"
                && e.accessible_name.as_deref() == Some("Edit Minecraft")
        }),
        "past records stay editable when tracking is off"
    );
    assert!(shown(&rig.rt, "button", "Enable tracking"));
    assert!(!says(
        &rig.rt,
        "Turn it on to see which apps held your attention this week, and how much time you spent in each."
    ));
}

fn click_first_edit(rig: &mut Rig) {
    let rect = rig
        .rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.role == "button"
                && e.accessible_name.as_deref() == Some("Edit Minecraft")
        })
        .min_by(|a, b| a.rect[1].total_cmp(&b.rect[1]))
        .expect("an Edit row")
        .rect;
    let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
    rig.rt.pointer_move(x, y);
    rig.rt.pointer_down(x, y);
    rig.rt.pointer_up(x, y);
    rig.sync();
}

#[test]
fn activity_edit_can_promote_current_category_to_an_app_default() {
    let mut rig = launch();
    click(&mut rig, "radio", "Activity");
    click(&mut rig, "button", "Enable tracking");
    rig.advance(MIN);
    click(&mut rig, "button", "Pause tracking");
    rig.advance(MIN);
    click(&mut rig, "button", "Resume tracking");
    rig.advance(MIN);
    assert!(says(&rig.rt, "2 min active"));
    click_first_edit(&mut rig);
    assert!(says(&rig.rt, "Current: Games"));
    click(&mut rig, "button", "Learning");
    assert!(says(&rig.rt, "Minecraft · 2 min"));
    click(&mut rig, "button", "By category");
    assert!(says(&rig.rt, "Learning · 1 min"));
    assert!(says(&rig.rt, "Games · 1 min"));
    click_first_edit(&mut rig);
    assert!(says(&rig.rt, "Current: Learning"));
    click(&mut rig, "button", "All weeks for this app");
    click(&mut rig, "button", "Learning");
    assert!(
        !says(&rig.rt, "APPLY TO"),
        "promoting a default closes the editor"
    );
    assert!(says(&rig.rt, "Learning · 2 min"));
    assert!(!says(&rig.rt, "Games · 1 min"));
    click_first_edit(&mut rig);
    assert!(
        says(&rig.rt, "Current: Learning"),
        "the untagged stretch acquires the app default"
    );
}

fn key_rect(rt: &Runtime<AppState>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("nothing keyed {key:?} on screen"))
        .rect
}

fn keyed(rt: &Runtime<AppState>, key: &str) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("nothing keyed {key:?} on screen"))
}

#[test]
fn activity_long_timeline_scrolls_and_keeps_the_last_edit_reachable() {
    let mut rig = launch();
    click(&mut rig, "radio", "Activity");
    click(&mut rig, "button", "Enable tracking");
    for _ in 0..10 {
        rig.advance(MIN);
        click(&mut rig, "button", "Pause tracking");
        rig.advance(MIN);
        click(&mut rig, "button", "Resume tracking");
    }
    assert!(says(&rig.rt, "10 min active"));
    let edits = |rt: &Runtime<AppState>| {
        rt.elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.role == "button"
                    && e.accessible_name.as_deref() == Some("Edit Minecraft")
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        edits(&rig.rt).len(),
        10,
        "ten separate foreground stretches"
    );
    let title_top = key_rect(&rig.rt, "activity/title")[1];
    let thumb = keyed(&rig.rt, "activity/thumb");
    let track = keyed(&rig.rt, "activity/track");
    assert!(
        thumb.rect[3] >= 28.0 && thumb.opacity > 0.0,
        "the scrollbar thumb is drawn when the report overflows: {thumb:?}"
    );
    assert!(
        track.rect[2] >= 4.0 && track.opacity > 0.0,
        "the scrollbar track is visible at rest: {track:?}"
    );
    let thumb_top = thumb.rect[1];

    press(&mut rig, Key::PageDown, Mods::NONE);
    assert!(
        key_rect(&rig.rt, "activity/title")[1] < title_top - 40.0,
        "PageDown scrolls the report"
    );
    press(&mut rig, Key::End, Mods::NONE);
    assert!(key_rect(&rig.rt, "activity/title")[1] < title_top - 100.0);
    let rows = edits(&rig.rt);
    let last = rows
        .iter()
        .max_by(|a, b| a.rect[1].total_cmp(&b.rect[1]))
        .expect("rows");
    assert!(
        last.rect[1] >= 56.0 - 0.5 && last.rect[1] + last.rect[3] <= 720.0 + 0.5,
        "End brings the last Edit into view: {:?}",
        last.rect
    );
    assert!(
        keyed(&rig.rt, "activity/thumb").rect[1] > thumb_top + 10.0,
        "the thumb follows the scroll"
    );
    press(&mut rig, Key::Home, Mods::NONE);
    assert!(
        (key_rect(&rig.rt, "activity/title")[1] - title_top).abs() < 2.0,
        "Home returns to the top"
    );
    rig.rt.focus_by_role("radio", "Activity");
    rig.sync();
    press(&mut rig, Key::End, Mods::NONE);
    assert_eq!(rig.rt.state.surface, Surface::Activity);
    assert!(
        key_rect(&rig.rt, "activity/title")[1] < title_top - 100.0,
        "End scrolls the report while focus is on the Activity tab"
    );
    press(&mut rig, Key::Home, Mods::NONE);
    assert!(
        (key_rect(&rig.rt, "activity/title")[1] - title_top).abs() < 2.0,
        "Home scrolls back to the top from the tab"
    );

    let rail = keyed(&rig.rt, "activity/rail").rect;
    let thumb = keyed(&rig.rt, "activity/thumb").rect;
    let x = thumb[0] + thumb[2] * 0.5;
    let from_y = thumb[1] + thumb[3] * 0.5;
    let to_y = rail[1] + rail[3] - 40.0;
    rig.rt.pointer_move(x, from_y);
    rig.rt.pointer_down(x, from_y);
    settle(&mut rig.rt);
    rig.rt.pointer_move(x, to_y);
    settle(&mut rig.rt);
    rig.rt.pointer_up(x, to_y);
    settle(&mut rig.rt);
    assert!(
        key_rect(&rig.rt, "activity/title")[1] < title_top - 100.0,
        "dragging the scrollbar thumb scrolls the report"
    );
    press(&mut rig, Key::Home, Mods::NONE);

    rig.rt.focus_by_role("button", "Pause tracking");
    rig.sync();
    let mut seen_edits = 0;
    for _ in 0..80 {
        press(&mut rig, Key::Tab, Mods::NONE);
        if focused_control(&rig.rt)
            .as_deref()
            .is_some_and(|n| n.starts_with("Edit Minecraft"))
        {
            let rect = rig
                .rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.focused)
                .map(|e| e.rect)
                .expect("focused row");
            assert!(
                rect[1] >= 56.0 - 0.5 && rect[1] + rect[3] <= 720.0 + 0.5,
                "keyboard focus scrolls its Edit into view: {rect:?}"
            );
            seen_edits += 1;
            if seen_edits == 10 {
                break;
            }
        }
    }
    assert_eq!(
        seen_edits, 10,
        "Tab reaches every Edit row through the bottom"
    );
    press(&mut rig, Key::Home, Mods::NONE);
    assert!(
        key_rect(&rig.rt, "activity/title")[1] < 200.0,
        "Home scrolls back up from the last Edit"
    );
}

#[test]
fn activity_is_reachable_by_keyboard_and_selected_state_is_clear() {
    let mut rig = launch();
    rig.rt.focus_by_role("radio", "Today");
    rig.sync();
    press(&mut rig, Key::Right, Mods::NONE);
    press(&mut rig, Key::Right, Mods::NONE);
    assert_eq!(region(&rig.rt).as_deref(), Some("History"));
    press(&mut rig, Key::Right, Mods::NONE);
    assert_eq!(region(&rig.rt).as_deref(), Some("Activity"));
    assert!(has_a11y_state(
        &a11y_role(&rig.rt, "radio-button", "Activity").expect("Activity radio node"),
        "checked"
    ));
    assert!(!has_a11y_state(
        &a11y_role(&rig.rt, "radio-button", "History").expect("History radio node"),
        "checked"
    ));
    press(&mut rig, Key::Escape, Mods::NONE);
    assert_eq!(region(&rig.rt).as_deref(), Some("Today"));
}

fn region(rt: &Runtime<AppState>) -> Option<String> {
    for surface in Surface::ALL {
        if shown(rt, "region", surface.label()) {
            return Some(surface.label().into());
        }
    }
    None
}

fn launch() -> Rig {
    Rig::launch(&temp_dir(), T0)
}

/// The profile read afresh, never the window's copy.
fn fresh(rig: &Rig) -> work_time_core::model::Snapshot {
    rig.timer()
        .read_wait(|e, now| e.snapshot(now))
        .unwrap()
        .unwrap()
}

// ---------------------------------------------------------------- the window and its switch

#[test]
fn the_window_opens_on_today_from_the_profile_the_timer_opened() {
    let rig = launch();
    assert!(matches!(rig.rt.state.engine(), EngineStatus::Ready(_)));
    assert_eq!(region(&rig.rt).as_deref(), Some("Today"));
    assert!(says(&rig.rt, "What’s first today?"));
    for surface in Surface::ALL {
        assert!(
            shown(&rig.rt, "radio", surface.label()),
            "{} in the switch",
            surface.label()
        );
    }
    assert!(says(&rig.rt, "0 Pomodoros today"));
    assert!(shown(&rig.rt, "button", "Mini window"));
    assert!(
        profile::database(&local(&rig.base)).exists(),
        "the profile lives in its own folder"
    );
}

#[test]
fn clicking_a_surface_in_the_switch_shows_its_screen() {
    let mut rig = launch();
    for surface in [
        Surface::History,
        Surface::Activity,
        Surface::Water,
        Surface::Scene,
        Surface::Today,
    ] {
        click(&mut rig, "radio", surface.label());
        assert_eq!(rig.rt.state.surface, surface);
    }
    click(&mut rig, "radio", "History");
    assert_eq!(region(&rig.rt).as_deref(), Some("History"));
}

#[test]
fn escape_returns_to_today_unless_command_is_held() {
    let mut rig = launch();
    for surface in [
        Surface::Scene,
        Surface::History,
        Surface::Activity,
        Surface::Water,
    ] {
        click(&mut rig, "radio", surface.label());
        press(&mut rig, Key::Escape, Mods::NONE);
        assert_eq!(rig.rt.state.surface, Surface::Today, "Esc from {surface:?}");
    }
    click(&mut rig, "radio", "Scene");
    press(&mut rig, Key::Escape, Mods::CMD);
    assert_eq!(
        rig.rt.state.surface,
        Surface::Scene,
        "Cmd-Esc is the platform's"
    );
}

#[test]
fn escape_or_leaving_today_ends_tidying_and_deletes_nothing() {
    const TIDY: &str = "Tidy up: choose to-dos to delete";
    let mut rig = launch();
    click(&mut rig, "textbox", "New to-do");
    type_text(&mut rig, "Draft the notes");
    press(&mut rig, Key::Enter, Mods::NONE);
    click(&mut rig, "button", TIDY);
    click(&mut rig, "button", "Strike out Draft the notes");
    assert!(shown(&rig.rt, "button", "Delete 1"));
    press(&mut rig, Key::Escape, Mods::NONE);
    assert!(!shown(&rig.rt, "button", "Delete 1"));
    assert_eq!(focused_control(&rig.rt).as_deref(), Some(TIDY));

    click(&mut rig, "button", TIDY);
    click(&mut rig, "button", "Strike out Draft the notes");
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "radio", "Today");
    assert!(shown(&rig.rt, "button", TIDY));
    assert!(!shown(&rig.rt, "button", "Delete 1"));
    assert_eq!(fresh(&rig).tasks.len(), 1);
}

#[test]
fn arrow_keys_move_between_surfaces_while_the_switch_has_focus() {
    let mut rig = launch();
    rig.rt.focus_by_role("radio", "Today");
    rig.sync();
    press(&mut rig, Key::Right, Mods::NONE);
    assert_eq!(rig.rt.state.surface, Surface::Scene);
    press(&mut rig, Key::Right, Mods::NONE);
    assert_eq!(rig.rt.state.surface, Surface::History);
    press(&mut rig, Key::Right, Mods::NONE);
    assert_eq!(rig.rt.state.surface, Surface::Activity);
    press(&mut rig, Key::Right, Mods::NONE);
    assert_eq!(rig.rt.state.surface, Surface::Water);
    for expected in [
        Surface::Activity,
        Surface::History,
        Surface::Scene,
        Surface::Today,
    ] {
        press(&mut rig, Key::Left, Mods::NONE);
        assert_eq!(rig.rt.state.surface, expected);
    }
    press(&mut rig, Key::Left, Mods::NONE);
    assert_eq!(rig.rt.state.surface, Surface::Water, "Left wraps to Water");
}

// ---------------------------------------------------------------- one timer across surfaces

#[test]
fn a_to_do_added_on_today_is_saved_and_play_runs_it_on_scene() {
    let mut rig = launch();
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    type_text(&mut rig, "Call the bank");
    press(&mut rig, Key::Enter, Mods::NONE);
    assert!(says(&rig.rt, "Added to Today · timer untouched"));
    assert_eq!(fresh(&rig).tasks[0].title, "Call the bank");
    assert_eq!(fresh(&rig).phase, "idle", "adding never starts the timer");

    click(&mut rig, "button", "Start focus on Call the bank");
    assert_eq!(rig.rt.state.surface, Surface::Scene, "Play opens Scene");
    let saved = fresh(&rig);
    assert_eq!(saved.phase, "focus");
    assert_eq!(saved.task_title.as_deref(), Some("Call the bank"));
    rig.advance(MIN);
    assert_eq!(
        clocks(&rig.rt, "24:00"),
        2,
        "Scene's dial and the bar's clock count down together"
    );
    click(&mut rig, "radio", "Today");
    assert!(
        named(&rig.rt, "24:00 left"),
        "Today's row shows the same clock"
    );
    assert_eq!(
        text_of(&rig.rt, "today/headline").as_deref(),
        Some("In focus")
    );
}

#[test]
fn the_switch_shows_the_running_clock_beside_scene_off_today() {
    let mut rig = launch();
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::StartFocus(StartFocusArgs {
            task_id: None,
            category: None,
        })),
    );
    rig.sync();
    rig.advance(2 * MIN);
    click(&mut rig, "radio", "History");
    assert_eq!(clocks(&rig.rt, "23:00"), 1, "History's bar shows the clock");
    click(&mut rig, "radio", "Today");
    assert_eq!(
        clocks(&rig.rt, "23:00"),
        0,
        "on Today the bar leaves the clock to the ledger"
    );
    assert!(named(&rig.rt, "23:00 left"));
}

#[test]
fn space_on_scene_starts_pauses_and_resumes_through_the_one_timer() {
    let mut rig = launch();
    dispatch(&mut rig.rt.state, Event::Navigate(Surface::Scene));
    rig.sync();
    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert_eq!(fresh(&rig).phase, "focus");
    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert!(fresh(&rig).paused);
    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert!(!fresh(&rig).paused);
    dispatch(&mut rig.rt.state, Event::Navigate(Surface::Today));
    rig.sync();
    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert!(!fresh(&rig).paused, "Space acts only on Scene");
}

#[test]
fn space_after_playing_a_today_to_do_pauses_once_without_the_account_panel() {
    let mut rig = launch();
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    type_text(&mut rig, "Plan launch checklist");
    press(&mut rig, Key::Enter, Mods::NONE);
    click(&mut rig, "button", "Start focus on Plan launch checklist");
    assert_eq!(rig.rt.state.surface, Surface::Scene);
    let started = fresh(&rig);
    assert_eq!(started.phase, "focus");
    assert!(!started.paused);
    let session = started.session_id.clone();

    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert!(
        !says(&rig.rt, "Sign in or register"),
        "Space on Scene must not open the account panel"
    );
    let paused = fresh(&rig);
    assert!(paused.paused, "the first Space pauses the focus");
    assert_eq!(paused.phase, "focus");
    assert_eq!(paused.session_id, session, "the same run");
    rig.advance(MIN);
    let held = fresh(&rig);
    assert!(held.paused, "the pause holds");
    assert_eq!(
        held.remaining_ms, paused.remaining_ms,
        "paused time stops counting down"
    );
    assert!(!says(&rig.rt, "Sign in or register"));

    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert!(!says(&rig.rt, "Sign in or register"));
    let resumed = fresh(&rig);
    assert!(!resumed.paused, "the second Space resumes");
    assert_eq!(resumed.session_id, session, "the same run");
    rig.advance(MIN);
    assert!(
        fresh(&rig).remaining_ms < held.remaining_ms,
        "the resumed run counts down"
    );
}

#[test]
fn space_after_starting_untitled_focus_from_today_pauses_once_without_the_account_panel() {
    let mut rig = launch();
    click(&mut rig, "button", "Start focus without a task");
    assert_eq!(rig.rt.state.surface, Surface::Scene);
    let started = fresh(&rig);
    assert_eq!(started.phase, "focus");
    assert!(!started.paused);
    let session = started.session_id.clone();

    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert!(
        !says(&rig.rt, "Sign in or register"),
        "Space on Scene must not open the account panel"
    );
    let paused = fresh(&rig);
    assert!(paused.paused, "the first Space pauses the untitled focus");
    assert_eq!(paused.session_id, session);

    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    let resumed = fresh(&rig);
    assert!(!resumed.paused, "the second Space resumes");
    assert_eq!(resumed.session_id, session);
    assert!(!says(&rig.rt, "Sign in or register"));
}

#[test]
fn scene_space_keeps_typed_spaces_in_jot_and_activates_a_focused_control() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    let started = fresh(&rig);
    let session = started.session_id.clone();
    let deadline = started.deadline_ms;

    rig.rt.focus_by_role("textbox", "Quick add");
    rig.sync();
    type_text(&mut rig, "call  the bank  now");
    let still_running = fresh(&rig);
    assert!(!still_running.paused, "typing spaces doesn't pause");
    assert_eq!(still_running.deadline_ms, deadline);
    press(&mut rig, Key::Enter, Mods::NONE);
    let tasks = fresh(&rig).tasks;
    assert_eq!(tasks.len(), 1);
    assert_eq!(
        tasks[0].title, "call  the bank  now",
        "spaces stay in the typed to-do"
    );
    let after_jot = fresh(&rig);
    assert_eq!(
        (after_jot.session_id.clone(), after_jot.deadline_ms),
        (session.clone(), deadline)
    );

    rig.rt.focus_by_role("button", "← Today");
    rig.sync();
    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    assert_eq!(
        rig.rt.state.surface,
        Surface::Today,
        "Space activates the deliberately focused button"
    );
    let after_back = fresh(&rig);
    assert!(!after_back.paused, "activating the button didn't pause");
    assert_eq!(after_back.session_id, session);
}

#[test]
fn history_focus_stays_in_the_week_nav_when_today_disables_itself() {
    let mut rig = launch();
    click(&mut rig, "radio", "History");
    click(&mut rig, "button", "Previous week");
    rig.rt.focus_by_role("button", "Today");
    rig.sync();
    assert_eq!(focused_control(&rig.rt).as_deref(), Some("Today"));

    press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    let after = focused_control(&rig.rt);
    assert!(
        matches!(
            after.as_deref(),
            Some("Previous week" | "Next week" | "Today")
        ),
        "focus stays on the week navigation after Today disables itself, got {after:?}"
    );
}

#[test]
fn water_focus_stays_on_the_amount_controls_when_less_disables_itself() {
    let mut rig = launch();
    click(&mut rig, "radio", "Water");
    rig.rt.focus_by_role("button", "Less");
    rig.sync();
    assert_eq!(focused_control(&rig.rt).as_deref(), Some("Less"));

    for _ in 0..120 {
        let less = rig.rt.find_by_role("button", "Less").unwrap();
        if less.disabled {
            break;
        }
        press(&mut rig, Key::Text(" ".into()), Mods::NONE);
    }
    assert!(rig.rt.find_by_role("button", "Less").unwrap().disabled);
    let after = focused_control(&rig.rt);
    assert!(
        after.is_some(),
        "focus stays on a surviving amount control after Less disables itself"
    );
}

#[test]
fn a_refused_change_is_said_in_words_until_dismissed() {
    let mut rig = launch();
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::TaskCreate(TaskCreateArgs {
            title: "   ".into(),
            estimate: None,
        })),
    );
    rig.sync();
    let notice = text_of(&rig.rt, "notice/text").expect("the refusal is on screen");
    assert!(!notice.is_empty());
    assert!(shown(&rig.rt, "alert", &notice), "announced");
    click(&mut rig, "button", "Dismiss");
    assert_eq!(text_of(&rig.rt, "notice/text"), None);
}

// ---------------------------------------------------------------- window-wide questions

#[test]
fn away_past_the_threshold_asks_keep_or_discard_and_keep_counts_it() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    rig.advance(5 * MIN);
    rig.sleep(4 * MIN);
    assert_eq!(fresh(&rig).phase, "gapPending");
    assert!(says(&rig.rt, "Away 4 min: keep or discard?"));
    press(&mut rig, Key::Escape, Mods::NONE);
    assert!(
        says(&rig.rt, "Away 4 min: keep or discard?"),
        "the clock waits for an answer; Escape doesn't dismiss it"
    );
    click(&mut rig, "button", "Keep it as focus");
    let s = fresh(&rig);
    assert_eq!(s.phase, "focus");
    assert_eq!(s.remaining_ms, Some(16 * MIN), "the 4 min away counted");
    assert!(!says(&rig.rt, "Away 4 min: keep or discard?"));
}

#[test]
fn discard_picks_the_countdown_back_up_where_it_was() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    rig.advance(5 * MIN);
    rig.sleep(3 * MIN);
    assert!(says(
        &rig.rt,
        "Keep counts the time away as focus. Discard picks the countdown back up at 20:00. The clock waits for your answer."
    ));
    click(&mut rig, "button", "Discard the time");
    let s = fresh(&rig);
    assert_eq!((s.phase, s.remaining_ms), ("focus", Some(20 * MIN)));
}

#[test]
fn extra_focus_is_offered_once_after_start_break_and_saved() {
    let mut rig = launch();
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    type_text(&mut rig, "Write intro");
    press(&mut rig, Key::Enter, Mods::NONE);
    click(&mut rig, "button", "Start focus on Write intro");
    rig.advance(25 * MIN + 7 * MIN);
    assert_eq!(fresh(&rig).phase, "focusOver");
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start 5-minute break");
    assert!(says(&rig.rt, "Add extra focus to Write intro?"));
    rig.rt.focus_by_role("textbox", "Extra focus minutes");
    rig.sync();
    rig.rt.state.extra.value = rune::TextEdit::new("9");
    click(&mut rig, "button", "Add minutes");
    assert!(
        says(&rig.rt, "Up to 7 min, the time since focus ended."),
        "too many minutes are explained"
    );
    rig.rt.state.extra.value = rune::TextEdit::new("5");
    click(&mut rig, "button", "Add minutes");
    assert!(!says(&rig.rt, "Add extra focus to Write intro?"));
    let s = fresh(&rig);
    assert_eq!(s.phase, "break", "the break kept running");
    assert_eq!(s.gap_edit.as_ref().map(|g| g.extra_min), Some(5));
    assert_eq!(s.today.focus_ms, 30 * MIN);
    rig.advance(MIN);
    assert!(
        !says(&rig.rt, "Add extra focus to Write intro?"),
        "once per gap"
    );
}

#[test]
fn quit_during_a_focus_asks_first_and_escape_keeps_focusing() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    rig.timer().request_quit();
    rig.sync();
    assert!(says(&rig.rt, wt_shell::quit::TITLE));
    press(&mut rig, Key::Escape, Mods::NONE);
    assert!(!says(&rig.rt, wt_shell::quit::TITLE));
    assert_eq!(
        rig.rt.state.surface,
        Surface::Scene,
        "Esc only closed the question"
    );
    assert_eq!(fresh(&rig).phase, "focus");
}

#[test]
fn the_mini_window_button_opens_one_mini_window() {
    let mut rig = launch();
    click(&mut rig, "button", "Mini window");
    click(&mut rig, "button", "Mini window");
    let minis = rig
        .rt
        .shared_window_keys()
        .into_iter()
        .filter(|k| *k == wt_shell::desktop::MINI_KEY)
        .count();
    assert_eq!(minis, 1);
}

// ---------------------------------------------------------------- History through the timer

#[test]
fn history_reads_the_finished_focus_through_the_timer_and_edits_it() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    rig.advance(25 * MIN);
    click(&mut rig, "button", "Start 5-minute break");
    rig.advance(5 * MIN);
    click(&mut rig, "radio", "History");
    rig.advance(1000);
    assert!(
        rig.rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .any(|t| t.contains("25m") || t.contains("25min")),
        "the finished focus is listed"
    );
    assert_eq!(fresh(&rig).today.pomodoros, 1);
    assert!(says(&rig.rt, "1 Pomodoro today"), "the bar counts it");
    let edit = rig
        .rt
        .elements()
        .into_iter()
        .filter(|e| e.role == "button")
        .filter_map(|e| e.label)
        .find(|l| l.starts_with("Edit "))
        .expect("the finished focus can be edited");
    click(&mut rig, "button", &edit);
    rig.rt.focus_by_role("textbox", "Category");
    settle(&mut rig.rt);
    rig.rt.key(KeyEvent {
        key: Key::End,
        mods: Mods::NONE,
    });
    for _ in 0..20 {
        rig.rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::NONE,
        });
    }
    type_text(&mut rig, "Deep work");
    click(&mut rig, "button", "Save category");
    rig.sync();
    assert!(
        rig.rt
            .elements()
            .into_iter()
            .filter_map(|e| e.label)
            .any(|l| l.starts_with("Deep work:")),
        "the edit ran through the timer and History reloaded it"
    );
}

// ---------------------------------------------------------------- alerts, profiles, data

#[test]
fn a_focus_that_ended_while_closed_alerts_once_at_launch_and_never_again() {
    let base = temp_dir();
    let (mut engine, _) = profile::open_profile(&local(&base), T0).unwrap();
    engine.start_focus(T0, None).unwrap();
    for now in (T0 + 1000..=T0 + 25 * MIN).step_by(30_000) {
        let _ = engine.tick(now);
    }
    drop(engine);

    let rig = Rig::launch(&base, T0 + 25 * MIN + 30_000);
    let first = rig.centre.titles();
    assert_eq!(first.len(), 1, "one alert at launch: {first:?}");
    rig.quit();

    let rig = Rig::launch(&base, T0 + 26 * MIN);
    assert!(rig.centre.titles().is_empty(), "never delivered twice");
}

#[test]
fn quitting_during_a_focus_counts_the_minutes_so_far_as_partial() {
    let base = temp_dir();
    let mut rig = Rig::launch(&base, T0);
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    rig.advance(3 * MIN);
    rig.quit();
    let rig = Rig::launch(&base, T0 + 4 * MIN);
    let s = rig.rt.state.snapshot().unwrap();
    assert_eq!(s.phase, "idle", "the quit ended the focus");
    assert_eq!(
        (s.today.focus_ms, s.today.pomodoros),
        (3 * MIN, 0),
        "its minutes count, with no Pomodoro"
    );
}

#[test]
fn today_shows_saved_sub_minute_effort_on_open_and_done_rows_and_after_relaunch() {
    let base = temp_dir();
    let mut rig = Rig::launch(&base, T0);
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    type_text(&mut rig, "Short review");
    press(&mut rig, Key::Enter, Mods::NONE);
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    type_text(&mut rig, "Untouched");
    press(&mut rig, Key::Enter, Mods::NONE);
    click(&mut rig, "button", "Start focus on Short review");
    rig.advance(20_000);
    click(&mut rig, "radio", "Today");
    let tasks = fresh(&rig).tasks;
    let id = tasks
        .iter()
        .find(|t| t.title == "Short review")
        .unwrap()
        .id
        .clone();
    let untouched = tasks
        .iter()
        .find(|t| t.title == "Untouched")
        .unwrap()
        .id
        .clone();
    assert_eq!(
        text_of(&rig.rt, &format!("today/effort/{untouched}")).as_deref(),
        Some("not started")
    );
    assert_eq!(
        text_of(&rig.rt, &format!("today/effort/{id}")),
        None,
        "an active row with no saved effort shows its live clock, not “not started”"
    );
    assert!(named(&rig.rt, "24:40 left"));

    click(&mut rig, "button", "Finish now, count as partial");
    assert_eq!(
        text_of(&rig.rt, &format!("today/effort/{id}")).as_deref(),
        Some("took 0 Pomodoros · <1min (<1min partial)"),
        "the stopped open row shows its saved sub-minute effort"
    );
    let saved = fresh(&rig);
    assert_eq!(saved.today.pomodoros, 0);
    let task = saved.tasks.iter().find(|t| t.id == id).unwrap();
    assert_eq!(
        (task.pomodoros, task.focus_ms, task.partial_ms),
        (0, 20_000, 20_000)
    );

    click(&mut rig, "button", "Start focus on Short review");
    rig.advance(10_000);
    click(&mut rig, "radio", "Today");
    assert_eq!(
        text_of(&rig.rt, &format!("today/effort/{id}")).as_deref(),
        Some("took 0 Pomodoros · <1min (<1min partial)"),
        "a running row keeps its saved sub-minute effort instead of “not started”"
    );
    click(&mut rig, "button", "Finish now, count as partial");
    click(&mut rig, "checkbox", "Done: Short review");
    assert_eq!(
        text_of(&rig.rt, &format!("today/effort/{id}")).as_deref(),
        Some("took 0 Pomodoros · <1min (<1min partial)"),
        "the done row keeps its sub-minute effort"
    );

    click(&mut rig, "radio", "History");
    rig.advance(1000);
    assert!(named(&rig.rt, "Pomodoros: 0"));
    let labels: Vec<String> = rig
        .rt
        .elements()
        .into_iter()
        .filter_map(|e| e.label)
        .collect();
    assert_eq!(
        labels
            .iter()
            .filter(
                |l| l.starts_with("Short review:") && l.contains("· <1min · This device · partial")
            )
            .count(),
        2,
        "History lists both partial stops under one minute: {labels:?}"
    );

    rig.quit();
    let mut rig = Rig::launch(&base, T0 + 2 * MIN);
    assert_eq!(
        text_of(&rig.rt, &format!("today/effort/{id}")).as_deref(),
        Some("took 0 Pomodoros · <1min (<1min partial)"),
        "the done row keeps its sub-minute effort after relaunch"
    );
    assert!(named(&rig.rt, "0 Pomodoros today"));
    click(&mut rig, "radio", "History");
    rig.advance(1000);
    assert!(named(&rig.rt, "Pomodoros: 0"));
    assert_eq!(
        rig.rt
            .elements()
            .into_iter()
            .filter_map(|e| e.label)
            .filter(
                |l| l.starts_with("Short review:") && l.contains("· <1min · This device · partial")
            )
            .count(),
        2,
        "History still agrees after relaunch"
    );
}

#[test]
fn a_profile_that_cannot_be_opened_is_shown_as_an_error_not_an_empty_day() {
    let base = temp_dir();
    std::fs::write(base.join("profiles"), "not a folder").unwrap();
    let rig = Rig::launch(&base, T0);
    assert!(matches!(rig.rt.state.engine(), EngineStatus::Failed(_)));
    assert!(says(&rig.rt, "Work Time couldn't open its data"));
    assert!(!says(&rig.rt, "What’s first today?"));
}

#[test]
fn switching_profiles_through_the_timer_resets_scene_and_history_to_the_new_one() {
    let mut rig = launch();
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::TaskCreate(TaskCreateArgs {
            title: "Local only".into(),
            estimate: None,
        })),
    );
    rig.sync();
    click(&mut rig, "radio", "History");
    let other = profile::account_profile(&rig.base, "user_ana");
    rig.timer()
        .apply_wait(move |e, now| profile::switch_profile(e, &other, now))
        .unwrap();
    rig.sync();
    let s = rig.rt.state.snapshot().unwrap();
    assert_ne!(s.profile, "local");
    assert!(
        s.tasks.is_empty(),
        "the account's profile has its own to-dos"
    );
    click(&mut rig, "radio", "Today");
    assert!(!says(&rig.rt, "Local only"));
}

#[test]
fn an_export_reads_the_open_profile_under_the_timer() {
    let mut rig = launch();
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::TaskCreate(TaskCreateArgs {
            title: "Exported to-do".into(),
            estimate: None,
        })),
    );
    rig.sync();
    let outcome = rig.accounts().handle(&Request::Export(ExportFormat::Json));
    let Outcome::Exported(saved) = outcome else {
        panic!("export failed: {outcome:?}");
    };
    let written =
        std::fs::read_to_string(std::path::Path::new(&saved.folder).join(&saved.file_name))
            .unwrap();
    assert!(written.contains("Exported to-do"));
}

#[test]
fn an_idle_tick_leaves_the_window_at_rest_and_a_running_focus_redraws() {
    let mut rig = launch();
    let idle = rig.rt.state.snapshot().unwrap().clone();
    let later = work_time_core::model::Snapshot {
        now_ms: idle.now_ms + 1000,
        ..idle.clone()
    };
    let drew = rig.rt.update_if(move |s: &mut AppState, tx: &mut Tx| {
        s.published(Published::Snapshot(Box::new(later)), tx)
    });
    assert!(!drew, "idle: only the clock moved");
    assert_eq!(
        rig.rt.state.snapshot().unwrap().now_ms,
        idle.now_ms + 1000,
        "the clock is still kept"
    );
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::StartFocus(StartFocusArgs {
            task_id: None,
            category: None,
        })),
    );
    rig.sync();
    let running = rig.rt.state.snapshot().unwrap().clone();
    let tick = work_time_core::model::Snapshot {
        now_ms: running.now_ms + 1000,
        ..running
    };
    let drew = rig.rt.update_if(move |s: &mut AppState, tx: &mut Tx| {
        s.published(Published::Snapshot(Box::new(tick)), tx)
    });
    assert!(drew, "the countdown moved");
}

#[test]
fn an_older_publication_never_replaces_an_answer_already_shown() {
    let mut rig = launch();
    let before = rig.rt.state.snapshot().unwrap().clone();
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    type_text(&mut rig, "Fresh");
    // The tick published before Add arrives after the answer is drawn.
    let stale = before.clone();
    rig.rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rig.rt.step_headless(1.0 / 60.0);
    assert_eq!(rig.rt.state.snapshot().unwrap().tasks.len(), 1);
    rig.rt
        .state
        .shell
        .receive(Published::Snapshot(Box::new(stale)));
    assert_eq!(
        rig.rt.state.snapshot().unwrap().tasks.len(),
        1,
        "the added to-do stays on screen"
    );
}

// ---------------------------------------------------------------- Water in the joined window

#[test]
fn the_header_drop_logs_the_usual_drink_from_today_and_undo_takes_it_back() {
    let mut rig = launch();
    assert_eq!(region(&rig.rt).as_deref(), Some("Today"));
    click(
        &mut rig,
        "button",
        "Log Glass, 250 ml. No drinks logged today",
    );
    rig.sync();
    let w = fresh(&rig).water;
    assert_eq!(
        (w.drinks_today, w.ml_today),
        (1, 250),
        "saved by the one timer"
    );
    assert_eq!(rig.rt.state.snapshot().unwrap().water.drinks_today, 1);
    click(&mut rig, "button", "Undo");
    rig.sync();
    assert_eq!(
        fresh(&rig).water.drinks_today,
        0,
        "Undo takes the same drink back"
    );
    assert_eq!(
        region(&rig.rt).as_deref(),
        Some("Today"),
        "never left Today"
    );
}

#[test]
fn the_header_arrow_opens_the_water_tab_on_the_same_totals() {
    let mut rig = launch();
    click(&mut rig, "button", "Open the Water tab");
    assert_eq!(rig.rt.state.surface, Surface::Water);
    assert_eq!(region(&rig.rt).as_deref(), Some("Water"));
    click(
        &mut rig,
        "button",
        "Log Glass, 250 ml. No drinks logged today",
    );
    rig.sync();
    assert_eq!(fresh(&rig).water.drinks_today, 1);
    press(&mut rig, Key::Escape, Mods::default());
    assert_eq!(rig.rt.state.surface, Surface::Today, "Esc leaves Water");
}

#[test]
fn a_drink_asked_for_just_before_a_profile_switch_lands_in_neither_profile() {
    let mut rig = launch();
    let (release, held) = std::sync::mpsc::channel::<()>();
    rig.timer().apply(move |_, _| {
        let _ = held.recv();
        Ok(Vec::new())
    });
    let other = profile::account_profile(&rig.base, "user_ana");
    rig.timer()
        .apply(move |e, now| profile::switch_profile(e, &other, now));
    rig.rt
        .click_by_role("button", "Log Glass, 250 ml. No drinks logged today");
    settle(&mut rig.rt);
    assert_eq!(
        rig.rt.state.snapshot().unwrap().profile,
        "local",
        "the window asked while still showing the local profile"
    );
    release.send(()).unwrap();
    rig.sync();
    let now = fresh(&rig);
    assert_ne!(now.profile, "local");
    assert_eq!(
        now.water.drinks_today, 0,
        "the account's profile gets nothing"
    );
    let local = profile::local_profile(&rig.base);
    rig.timer()
        .apply_wait(move |e, now| profile::switch_profile(e, &local, now))
        .unwrap();
    rig.sync();
    assert_eq!(
        fresh(&rig).water.drinks_today,
        0,
        "nor does the one it was asked in"
    );
}

#[test]
fn the_water_card_at_a_break_shows_on_today_and_drank_logs_without_touching_the_timer() {
    let mut rig = launch();
    rig.timer()
        .apply_wait(|e, now| e.start_focus(now, None))
        .unwrap();
    rig.advance(25 * MIN);
    rig.timer().apply_wait(|e, now| e.start_break(now)).unwrap();
    rig.sync();
    assert_eq!(region(&rig.rt).as_deref(), Some("Today"));
    assert!(says(&rig.rt, "Water?"));
    click(&mut rig, "button", "Drank Glass, 250 ml");
    rig.sync();
    let s = fresh(&rig);
    assert_eq!(s.water.drinks_today, 1);
    assert_eq!(s.phase, "break", "the timer is untouched");
    assert!(!says(&rig.rt, "Water?"), "the card leaves once answered");
}

#[test]
fn the_water_card_stays_below_a_two_row_bar() {
    let mut rig = launch();
    rig.timer()
        .apply_wait(|e, now| e.start_focus(now, None))
        .unwrap();
    rig.advance(25 * MIN);
    rig.timer().apply_wait(|e, now| e.start_break(now)).unwrap();
    rig.sync();
    for (width, buttons, bar) in [
        (1024.0, 0.0, 56.0),
        (760.0, 0.0, 56.0),
        (760.0, 61.0, 112.0),
        (720.0, 0.0, 112.0),
    ] {
        rig.rt.set_viewport((width, crate::app::MIN_SIZE.1), 1.0);
        rig.rt.set_titlebar_inset(buttons);
        for tab in ["Today", "Scene", "Water"] {
            click(&mut rig, "radio", tab);
            rig.settle();
            let card = rig
                .rt
                .elements()
                .into_iter()
                .find(|e| {
                    !e.exiting
                        && e.role == "region"
                        && e.key
                            .as_deref()
                            .is_some_and(|k| k.starts_with("water/nudge/"))
                })
                .unwrap();
            assert_eq!(
                card.rect[1],
                bar + 12.0,
                "{tab} at {width} with {buttons} reserved"
            );
        }
    }
    rig.quit();
}

#[test]
fn scene_and_water_fill_the_window_under_the_bar_as_on_main() {
    let mut rig = launch();
    let top = |rt: &Runtime<AppState>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("no {key}"))
            .rect[1]
    };
    click(&mut rig, "radio", "Water");
    assert_eq!(
        top(&rig.rt, "water"),
        0.0,
        "Water starts at the window's top"
    );
    assert_eq!(
        top(&rig.rt, "water/col-left"),
        80.0,
        "its cards start 80 below the window's top, under the bar"
    );
    click(&mut rig, "radio", "Scene");
    assert_eq!(
        top(&rig.rt, "scene/root"),
        0.0,
        "the sky starts at the window's top"
    );
    click(&mut rig, "radio", "Today");
    assert!(
        top(&rig.rt, "today") >= crate::app::BAR_HEIGHT,
        "Today sits below the bar"
    );
}

#[test]
fn a_tick_landing_during_the_scenery_crossfade_does_not_snap_it() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    dispatch(
        &mut rig.rt.state,
        Event::Engine(Command::SetScenery(work_time_core::commands::SceneryArgs {
            scenery: "coast".into(),
        })),
    );
    rig.timer().reconcile();
    let _ = rig.timer().read_wait(|_, _| ());
    for _ in 0..6 {
        rig.rt.step_headless(1.0 / 60.0);
    }
    let coast = rig
        .rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("scene/coast"))
        .unwrap()
        .opacity;
    assert!(coast > 0.0 && coast < 1.0, "still crossfading: {coast}");
}

// ------------------------------------------------- verifier regressions (NAU-431, round 1)

/// Holds the timer, queues a switch to an account's profile behind the hold, and lets it go
/// `after` from now: a write asked meanwhile was asked while the local profile was shown.
fn switch_behind_a_hold(rig: &Rig, after: std::time::Duration) {
    let (go, held) = std::sync::mpsc::channel::<()>();
    rig.timer().apply(move |_, _| {
        let _ = held.recv();
        Ok(Vec::new())
    });
    let other = profile::account_profile(&rig.base, "user_ana");
    rig.timer()
        .apply(move |e, now| profile::switch_profile(e, &other, now));
    std::thread::spawn(move || {
        std::thread::sleep(after);
        let _ = go.send(());
    });
}

#[test]
fn a_to_do_jotted_on_scene_just_before_a_profile_switch_lands_in_neither_profile() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    rig.rt.focus_by_role("textbox", "Quick add");
    settle(&mut rig.rt);
    type_text(&mut rig, "Private local draft");
    switch_behind_a_hold(&rig, std::time::Duration::from_millis(100));
    rig.rt.click_by_role("button", "Add to Today");
    settle(&mut rig.rt);
    std::thread::sleep(std::time::Duration::from_millis(200));
    rig.sync();
    let now = fresh(&rig);
    assert_ne!(now.profile, "local");
    assert!(now.tasks.is_empty(), "the account's profile gets nothing");
    assert_eq!(
        rig.rt.state.notice.as_deref(),
        Some(crate::engine::PROFILE_CHANGED)
    );
}

#[test]
fn a_to_do_added_on_today_just_before_a_profile_switch_lands_in_neither_profile() {
    let mut rig = launch();
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    for ch in "Private local draft".chars() {
        rig.rt.key(KeyEvent {
            key: Key::Text(ch.to_string()),
            mods: Mods::NONE,
        });
        rig.rt.step_headless(1.0 / 60.0);
    }
    rig.settle();
    switch_behind_a_hold(&rig, std::time::Duration::from_millis(150));
    rig.rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rig.rt.step_headless(1.0 / 60.0);
    rig.sync();
    let now = fresh(&rig);
    assert_ne!(now.profile, "local");
    assert!(now.tasks.is_empty(), "the account's profile gets nothing");
    let local = profile::local_profile(&rig.base);
    rig.timer()
        .apply_wait(move |e, now| profile::switch_profile(e, &local, now))
        .unwrap();
    assert!(fresh(&rig).tasks.is_empty(), "nor the local one");
}

#[test]
fn at_the_smallest_window_every_bar_control_is_on_screen() {
    let mut rig = Rig::launch_at(&temp_dir(), T0, crate::app::MIN_SIZE);
    rig.sync();
    for (role, name) in [
        ("radio", "Today"),
        ("radio", "Water"),
        ("button", "Mini window"),
        ("button", "Notifications"),
        ("button", "Open the Water tab"),
        ("button", "Account: Sign in"),
    ] {
        let e = rig
            .rt
            .find_by_role(role, name)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let [x, y, w, h] = e.rect;
        assert!(
            x >= 0.0 && x + w <= crate::app::MIN_SIZE.0 && y + h <= 2.0 * crate::app::BAR_HEIGHT,
            "{name} at {:?}",
            e.rect
        );
    }
}

#[test]
fn an_open_history_reloads_when_a_sync_lands() {
    let mut rig = launch();
    rig.timer()
        .apply_wait(|e, now| e.start_focus(now, None))
        .unwrap();
    rig.advance(25 * MIN);
    let id = fresh(&rig).session_id.unwrap();
    click(&mut rig, "radio", "History");
    let shows = |rig: &Rig, words: &str| {
        rig.rt
            .elements()
            .into_iter()
            .filter_map(|e| e.label)
            .any(|l| l.contains(words))
    };
    assert!(shows(&rig, "General"));
    rig.timer()
        .apply_wait(move |e, _| {
            e.set_session_category(&id, "Synced")?;
            Ok(Vec::new())
        })
        .unwrap();
    let mut view = rig.accounts().view();
    view.sync.last_synced_at = Some(T0 + 26 * MIN);
    crate::account::receive(
        &mut rig.rt.state.account,
        crate::account::AccountUpdate::View(view),
    );
    rig.sync();
    rig.sync();
    assert!(
        shows(&rig, "Synced"),
        "the open day shows what sync brought"
    );
}

/// Ana signed in, as the accounts service would publish it.
fn signed_in(rig: &mut Rig, state: crate::account::sync::SyncStatus, last: Option<i64>) {
    use crate::account::auth::{Account, AuthStatus};
    let mut view = rig.accounts().view();
    view.auth.status = AuthStatus::SignedIn;
    view.auth.message = None;
    view.auth.account = Some(Account {
        id: "user_ana".into(),
        email: Some("ana@example.com".into()),
        name: None,
    });
    view.sync.state = state;
    view.sync.last_synced_at = last;
    crate::account::receive(
        &mut rig.rt.state.account,
        crate::account::AccountUpdate::View(view),
    );
    rig.rt.invalidate();
    rig.sync();
}

#[test]
fn account_stays_reachable_beside_the_running_clock_on_water() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    click(&mut rig, "button", "Start focus");
    click(&mut rig, "radio", "Water");
    signed_in(&mut rig, crate::account::sync::SyncStatus::Synced, None);
    let email = "alexandra.montgomery+work@example.com";
    let auth = &mut rig.rt.state.account.view.as_mut().unwrap().auth;
    auth.account.as_mut().unwrap().email = Some(email.into());
    rig.rt.invalidate();
    let name = format!("Account: {email}");
    for width in [
        1440.0, 1241.0, 1101.0, 1030.0, 1001.0, 721.0, 720.0, 1030.0, 1440.0,
    ] {
        rig.rt.set_viewport((width, crate::app::MIN_SIZE.1), 1.0);
        rig.settle();
        bar_controls_are_clear(&rig, width);
        click(&mut rig, "button", &name);
        assert!(text_of(&rig.rt, "account/note").unwrap().contains(email));
        press(&mut rig, Key::Escape, Mods::default());
    }
    click(
        &mut rig,
        "button",
        "Log Glass, 250 ml. No drinks logged today",
    );
    assert_eq!(fresh(&rig).water.ml_today, 250);
    rig.advance(MIN);
    assert!(bar_clock_visible(&rig, "24:00"));
    rig.quit();
}

#[test]
fn account_says_how_long_ago_the_last_sync_was_and_keeps_counting_while_idle() {
    use crate::account::sync::SyncStatus;
    let mut rig = Rig::launch_at(&temp_dir(), T0, crate::app::MIN_SIZE);
    signed_in(&mut rig, SyncStatus::Synced, None);
    click(&mut rig, "button", "Account: ana@example.com");
    assert!(says(&rig.rt, "No sync confirmed yet"));

    signed_in(&mut rig, SyncStatus::Synced, Some(T0));
    assert!(says(&rig.rt, "Last synced just now"));
    assert!(says(&rig.rt, "Syncs about every 30 sec while open"));
    // Nothing else happens in the window; only the clock moves.
    rig.advance(MIN);
    assert!(says(&rig.rt, "Last synced 1 min ago"));
    rig.advance(29 * MIN);
    assert!(says(&rig.rt, "Last synced 30 min ago"));
    assert!(!says(&rig.rt, "Last synced 1 min ago"));

    signed_in(&mut rig, SyncStatus::Offline, Some(T0));
    assert!(says(&rig.rt, "Offline"));
    assert!(says(&rig.rt, "Last synced 30 min ago"));
    assert!(says(&rig.rt, "Retries by itself within about 5 min"));
    assert!(!mentions(&rig.rt, "every 30 sec"));

    signed_in(&mut rig, SyncStatus::Synced, Some(T0 - 90 * MIN));
    assert!(says(&rig.rt, "Last synced 2 hours ago"));
    signed_in(&mut rig, SyncStatus::Synced, Some(T0 - 24 * 60 * MIN));
    assert!(says(&rig.rt, "Last synced 1 day ago"));
}

fn bar_clock_visible(rig: &Rig, value: &str) -> bool {
    let status = rig.rt.elements().into_iter().any(|e| {
        !e.exiting && e.key.as_deref() == Some("nav-clock-1") && e.rect[2] > 0.0 && e.rect[3] > 0.0
    });
    status && clocks(&rig.rt, value) >= 1
}

fn bar_controls_are_clear(rig: &Rig, width: f32) {
    let bar = if width <= crate::app::NARROW {
        2.0 * crate::app::BAR_HEIGHT
    } else {
        crate::app::BAR_HEIGHT
    };
    let controls: Vec<_> = rig
        .rt
        .elements()
        .into_iter()
        .filter(|e| {
            !e.exiting
                && e.rect[2] > 0.0
                && e.rect[3] > 0.0
                && e.rect[1] + e.rect[3] <= bar + 0.5
                && matches!(e.role, "radio" | "button" | "combobox")
        })
        .collect();
    let scene = controls
        .iter()
        .find(|e| e.accessible_name.as_deref() == Some("Scene"))
        .expect("Scene stays in the bar");
    let clock = rig
        .rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some("nav-clock-1"))
        .expect("the bar has its live clock");
    let [cx, cy, cw, ch] = clock.rect;
    let [sx, sy, sw, sh] = scene.rect;
    assert!(
        cx >= sx - 0.5 && cx + cw <= sx + sw + 0.5 && cy >= sy - 0.5 && cy + ch <= sy + sh + 0.5,
        "the clock {clock:?} stays inside the Scene segment {scene:?}"
    );
    for e in &controls {
        let [x, y, w, h] = e.rect;
        assert!(
            x >= -0.5 && x + w <= width + 0.5 && y >= -0.5 && y + h <= bar + 0.5,
            "{:?} at {:?} leaves the {width}x{bar} bar",
            e.accessible_name.clone().or(e.label.clone()),
            e.rect
        );
    }
    for (i, a) in controls.iter().enumerate() {
        for b in controls.iter().skip(i + 1) {
            let [ax, ay, aw, ah] = a.rect;
            let [bx, by, bw, bh] = b.rect;
            let overlap = ax < bx + bw - 0.5
                && bx < ax + aw - 0.5
                && ay < by + bh - 0.5
                && by < ay + ah - 0.5;
            assert!(
                !overlap,
                "{:?} overlaps {:?} at width {width}",
                a.accessible_name.clone().or(a.label.clone()),
                b.accessible_name.clone().or(b.label.clone())
            );
        }
        if a.key.as_deref() != Some("nav-item-1") {
            let [ax, ay, aw, ah] = a.rect;
            let overlap = cx < ax + aw - 0.5
                && ax < cx + cw - 0.5
                && cy < ay + ah - 0.5
                && ay < cy + ch - 0.5;
            assert!(
                !overlap,
                "the clock overlaps {:?} at width {width}",
                a.accessible_name.clone().or(a.label.clone())
            );
        }
    }
}

#[test]
fn the_bar_leaves_room_for_the_macos_window_buttons() {
    const BUTTONS: f32 = 70.0;
    let mut rig = launch();
    signed_in(&mut rig, crate::account::sync::SyncStatus::Synced, None);
    let tab = |rig: &Rig, name: &str| {
        rig.rt
            .elements()
            .into_iter()
            .find(|e| !e.exiting && e.role == "radio" && e.accessible_name.as_deref() == Some(name))
            .unwrap()
            .rect
    };
    let controls = |rig: &Rig| -> Vec<[f32; 4]> {
        rig.rt
            .elements()
            .into_iter()
            .filter(|e| {
                !e.exiting
                    && e.rect[2] > 0.0
                    && e.rect[1] < 2.0 * crate::app::BAR_HEIGHT
                    && e.key.as_deref().is_some_and(|k| {
                        k.starts_with("nav-item")
                            || k == "mini-open"
                            || k.starts_with("account")
                            || k == "brand"
                    })
            })
            .map(|e| e.rect)
            .collect()
    };
    for width in [1440.0, 1311.0, 1100.0, 1024.0, 791.0, 790.0, 721.0, 720.0] {
        rig.rt.set_viewport((width, crate::app::MIN_SIZE.1), 1.0);
        rig.rt.set_titlebar_inset(0.0);
        rig.settle();
        let without = controls(&rig);
        rig.rt.set_titlebar_inset(BUTTONS);
        rig.settle();
        for [x, y, w, h] in controls(&rig) {
            assert!(
                y >= crate::app::BAR_HEIGHT || x >= BUTTONS,
                "a control at {x},{y} sits under the window buttons at width {width}"
            );
            assert!(
                x + w <= width + 0.5,
                "a control {w}x{h} leaves width {width}"
            );
        }
        let [today, scene] = ["Today", "Scene"].map(|name| tab(&rig, name));
        assert!(
            today[0] + today[2] <= scene[0] + 0.5,
            "tabs overlap at {width}"
        );
        click(&mut rig, "radio", "History");
        assert_eq!(rig.rt.state.surface, Surface::History);
        click(&mut rig, "radio", "Today");
        assert_eq!(rig.rt.state.surface, Surface::Today);
        // Full screen takes the buttons away, and the bar goes back.
        rig.rt.set_titlebar_inset(0.0);
        rig.settle();
        assert_eq!(controls(&rig), without, "width {width}");
    }
    rig.quit();
}

#[test]
fn compact_bar_keeps_the_running_clock_visible_on_every_tab() {
    for (width, height) in [(840.0, 560.0), (720.0, 520.0), (721.0, 520.0)] {
        let mut rig = Rig::launch_at(&temp_dir(), T0, (width, height));
        rig.rt.focus_by_role("textbox", "New to-do");
        rig.sync();
        type_text(&mut rig, "Plan launch checklist");
        press(&mut rig, Key::Enter, Mods::NONE);
        click(&mut rig, "button", "Start focus on Plan launch checklist");
        rig.advance(2 * MIN);
        let session = fresh(&rig).session_id.unwrap();
        for (tab, exact) in [
            ("History", true),
            ("Activity", true),
            ("Water", true),
            ("Scene", false),
        ] {
            click(&mut rig, "radio", tab);
            assert!(
                bar_clock_visible(&rig, "23:00"),
                "{tab} at {width}x{height} shows the running clock"
            );
            if exact {
                assert_eq!(
                    clocks(&rig.rt, "23:00"),
                    1,
                    "{tab} shows the bar clock once"
                );
            }
            bar_controls_are_clear(&rig, width);
            let s = fresh(&rig);
            assert_eq!(
                s.session_id.as_deref(),
                Some(session.as_str()),
                "switching to {tab} keeps the same timer"
            );
            assert!(!s.paused);
        }
        rig.advance(MIN);
        click(&mut rig, "radio", "History");
        assert!(
            bar_clock_visible(&rig, "22:00"),
            "the compact bar clock ticks with the timer"
        );
        click(&mut rig, "radio", "Today");
        assert!(
            !rig.rt
                .elements()
                .into_iter()
                .any(|e| !e.exiting && e.key.as_deref() == Some("nav-clock-1")),
            "Today leaves the bar clock to the ledger"
        );
        assert!(
            named(&rig.rt, "22:00 left"),
            "Today's row carries the clock"
        );
        let s = fresh(&rig);
        assert_eq!(s.session_id.as_deref(), Some(session.as_str()));
        assert_eq!((s.phase, s.paused), ("focus", false));
        rig.quit();
    }
}

#[test]
fn compact_bar_shows_a_paused_focus_and_resume_keeps_the_same_run() {
    for (width, height) in [(840.0, 560.0), (720.0, 520.0), (721.0, 520.0)] {
        let mut rig = Rig::launch_at(&temp_dir(), T0, (width, height));
        click(&mut rig, "radio", "Scene");
        click(&mut rig, "button", "Start focus");
        rig.advance(2 * MIN);
        click(&mut rig, "button", "Pause");
        let paused = fresh(&rig);
        assert!(paused.paused);
        let session = paused.session_id.unwrap();
        click(&mut rig, "radio", "History");
        assert!(
            named(&rig.rt, "Paused, 23:00 left"),
            "History at {width}x{height} names the paused clock"
        );
        assert_eq!(
            clocks(&rig.rt, "23:00"),
            0,
            "a paused clock is not shown as running"
        );
        assert!(
            rig.rt.elements().into_iter().any(|e| {
                !e.exiting
                    && e.key.as_deref() == Some("nav-clock-1-pause")
                    && e.rect[2] > 0.0
                    && e.rect[3] > 0.0
            }),
            "the pause glyph is drawn at {width}x{height}"
        );
        bar_controls_are_clear(&rig, width);
        rig.advance(2 * MIN);
        assert!(
            named(&rig.rt, "Paused, 23:00 left"),
            "the paused countdown holds at {width}x{height}"
        );
        click(&mut rig, "radio", "Water");
        assert!(
            named(&rig.rt, "Paused, 23:00 left"),
            "the paused indicator follows to Water at {width}x{height}"
        );
        assert_eq!(fresh(&rig).session_id.as_deref(), Some(session.as_str()));
        click(&mut rig, "radio", "Scene");
        assert!(
            named(&rig.rt, "Paused, 23:00 left"),
            "the paused indicator follows to Scene at {width}x{height}"
        );
        bar_controls_are_clear(&rig, width);
        click(&mut rig, "radio", "Today");
        assert!(
            named(&rig.rt, "23:00 left"),
            "Today's row shows the held clock"
        );
        click(&mut rig, "button", "Resume focus");
        click(&mut rig, "radio", "History");
        assert!(
            bar_clock_visible(&rig, "23:00"),
            "Resume returns the running clock at {width}x{height}"
        );
        assert!(!named(&rig.rt, "Paused, 23:00 left"));
        rig.advance(MIN);
        assert!(bar_clock_visible(&rig, "22:00"));
        let resumed = fresh(&rig);
        assert_eq!(
            resumed.session_id.as_deref(),
            Some(session.as_str()),
            "Resume carries on the same run"
        );
        assert!(!resumed.paused);
        rig.quit();
    }
}

/// Whether the bar's Today segment shows its `T` keycap at the current width.
fn today_keycap(rig: &Rig) -> bool {
    let today = rig
        .rt
        .find_by_role("radio", "Today")
        .expect("Today stays in the bar");
    let [x, y, w, h] = today.rect;
    rig.rt.elements().into_iter().any(|e| {
        !e.exiting
            && e.opacity > 0.0
            && e.text.as_deref() == Some("T")
            && e.rect[2] > 0.0
            && e.rect[3] > 0.0
            && e.rect[0] >= x - 0.5
            && e.rect[1] >= y - 0.5
            && e.rect[0] + e.rect[2] <= x + w + 0.5
            && e.rect[1] + e.rect[3] <= y + h + 0.5
    })
}

#[test]
fn the_today_t_keycap_shows_only_on_scene_where_t_returns_to_today() {
    let mut rig = launch();
    assert!(!today_keycap(&rig), "Today does not advertise T");
    for surface in [Surface::History, Surface::Water] {
        click(&mut rig, "radio", surface.label());
        assert!(
            !today_keycap(&rig),
            "{} does not advertise T",
            surface.label()
        );
        press(&mut rig, Key::Text("t".into()), Mods::NONE);
        assert_eq!(rig.rt.state.surface, surface, "T stays put on {surface:?}");
    }
    click(&mut rig, "radio", "Scene");
    assert!(today_keycap(&rig), "Scene advertises T");
    press(&mut rig, Key::Text("t".into()), Mods::NONE);
    assert_eq!(rig.rt.state.surface, Surface::Today);
    assert!(!today_keycap(&rig), "the keycap leaves with Scene");
}

#[test]
fn typing_t_on_scene_and_today_still_types_instead_of_navigating() {
    let mut rig = launch();
    click(&mut rig, "radio", "Scene");
    rig.rt.focus_by_role("textbox", "Quick add");
    rig.sync();
    type_text(&mut rig, "test the tea");
    assert_eq!(
        rig.rt.state.surface,
        Surface::Scene,
        "typing t in Jot stays on Scene"
    );
    press(&mut rig, Key::Enter, Mods::NONE);
    let tasks = fresh(&rig).tasks;
    assert!(
        tasks.iter().any(|t| t.title == "test the tea"),
        "the jot keeps its typed t: {:?}",
        tasks.iter().map(|t| &t.title).collect::<Vec<_>>()
    );
    click(&mut rig, "radio", "Today");
    rig.rt.focus_by_role("textbox", "New to-do");
    rig.sync();
    type_text(&mut rig, "toast");
    assert_eq!(rig.rt.state.surface, Surface::Today);
    press(&mut rig, Key::Enter, Mods::NONE);
    let tasks = fresh(&rig).tasks;
    assert!(
        tasks.iter().any(|t| t.title == "toast"),
        "the Today to-do keeps its typed t"
    );
}

#[test]
fn coming_back_from_system_settings_updates_the_open_notifications_panel() {
    fn wait_for(rig: &mut Rig, name: &str) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !rig
            .rt
            .elements()
            .iter()
            .any(|e| !e.exiting && e.label.as_deref().is_some_and(|l| l.starts_with(name)))
        {
            assert!(std::time::Instant::now() < end, "never on screen: {name}");
            std::thread::sleep(std::time::Duration::from_millis(5));
            rig.settle();
        }
    }
    let mut rig = launch();
    rig.rt.window_focus(true);
    click(&mut rig, "button", "Notifications");
    wait_for(&mut rig, "This system allows Work Time's notifications.");

    rig.rt.window_focus(false);
    rig.settle();
    rig.centre.blocked.store(true, Ordering::SeqCst);
    rig.rt.window_focus(true);
    wait_for(
        &mut rig,
        "This system's notification service refused Work Time.",
    );
}
