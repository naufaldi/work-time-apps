//! Scene in the joined app: the real composition over the shell's one timer, a temp profile
//! and a test clock. With `SCENE_RENDERS=<dir>` the tests also write the real Rune captures.

use std::sync::atomic::Ordering;

use rune::Runtime;
use work_time_core::commands::{SceneryArgs, StartFocusArgs};

use super::Host;
use crate::engine::Command;
use crate::harness::{Driver, MIN, Rig, T0, temp_dir};
use crate::wiring::{AppState, Event, Surface};

type Window = AppState;

fn sync(rt: &mut Runtime<Window>, f: &Driver) {
    for _ in 0..3 {
        f.flush();
        for _ in 0..12 {
            rt.frame(1.0 / 60.0);
        }
    }
}

/// Moves the clock in ticks under the gap threshold, as an awake computer does.
fn advance(f: &Driver, ms: i64) {
    let mut left = ms;
    while left > 0 {
        let delta = left.min(30_000);
        f.clock.fetch_add(delta, Ordering::SeqCst);
        f.tick();
        f.flush();
        left -= delta;
    }
}

/// The app at `size` (the whole window: the bar is 56pt of it), showing Scene.
fn start(size: (f32, f32)) -> (Runtime<Window>, Driver) {
    let (mut rt, f) =
        Rig::launch_at(&temp_dir(), T0, (size.0, size.1 + crate::app::BAR_HEIGHT)).split();
    rt.state.dispatch(Event::Navigate(Surface::Scene));
    sync(&mut rt, &f);
    (rt, f)
}

fn capture(rt: &mut Runtime<Window>, name: &str) {
    if let Some(dir) = std::env::var_os("SCENE_RENDERS") {
        let (w, h, rgba) = rt.capture_subtree_pixels("app").unwrap().to_rgba().unwrap();
        rune::render::write_png(
            &std::path::PathBuf::from(dir).join(format!("{name}.png")),
            w,
            h,
            &rgba,
        )
        .unwrap();
    }
}

#[test]
fn hovering_scene_controls_highlights_only_until_leave_without_activating() {
    let (mut rt, f) = start((1100., 820.));
    rt.set_system_reduced_motion(true);
    rt.click_by_role("button", "Start focus");
    sync(&mut rt, &f);
    rt.pointer_move(2., 400.);
    sync(&mut rt, &f);
    let deadline = rt.state.snapshot().unwrap().deadline_ms;
    let mut missing = Vec::new();
    for control in rt
        .elements()
        .into_iter()
        .filter(|e| !e.exiting && matches!(e.role, "radio" | "button" | "combobox"))
    {
        let name = control.accessible_name.unwrap();
        let [x, y, w, h] = control.rect;
        rt.pointer_move(x + w / 2., y + h / 2.);
        sync(&mut rt, &f);
        let hovered = rt.find_by_role(control.role, &name).unwrap();
        assert_eq!(hovered.rect, control.rect, "{name} moved");
        if hovered.effective_fill == control.effective_fill {
            missing.push(name.clone());
        }
        if matches!(
            name.as_str(),
            "Pause" | "History" | "Add to Today" | "Mini window"
        ) {
            capture(&mut rt, &name);
        }
        rt.pointer_move(2., 400.);
        sync(&mut rt, &f);
        let left = rt.find_by_role(control.role, &name).unwrap();
        assert_eq!(
            left.effective_fill, control.effective_fill,
            "{name} stayed highlighted"
        );
    }
    assert_eq!(rt.state.surface, Surface::Scene);
    assert_eq!(rt.state.snapshot().unwrap().deadline_ms, deadline);
    assert!(missing.is_empty(), "no hover feedback on {missing:?}");
}

#[test]
fn every_landscape_shows_the_same_live_countdown() {
    let (mut rt, f) = start((1200., 700.));
    rt.state
        .dispatch(Event::Engine(Command::StartFocus(StartFocusArgs {
            task_id: None,
            category: None,
        })));
    sync(&mut rt, &f);
    advance(&f, 6 * MIN + 1000);
    let mut seen = 0;
    for name in ["hills", "coast", "pines"] {
        rt.state
            .dispatch(Event::Engine(Command::SetScenery(SceneryArgs {
                scenery: name.into(),
            })));
        sync(&mut rt, &f);
        capture(&mut rt, name);
        if dial(&rt).as_deref() == Some("18:59") {
            seen += 1;
        }
    }
    assert_eq!(seen, 3);
}

#[test]
fn quick_add_does_not_retime_focus_and_pause_holds_until_resume() {
    let (mut rt, f) = start((720., 460.));
    capture(&mut rt, "compact");
    rt.click_by_role("button", "Start focus");
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "focus");
    let deadline = rt.state.snapshot().unwrap().deadline_ms;
    rt.click_by_role("textbox", "Quick add");
    for ch in "Read notes".chars() {
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(ch.to_string()),
            mods: Default::default(),
        });
    }
    rt.click_by_role("button", "Add to Today");
    sync(&mut rt, &f);
    let s = rt.state.snapshot().unwrap();
    assert_eq!(s.tasks.len(), 1);
    assert_eq!(s.tasks[0].title, "Read notes");
    assert_eq!(s.deadline_ms, deadline);
    assert_eq!(s.task_id, None);
    rt.click_by_role("button", "Pause");
    sync(&mut rt, &f);
    capture(&mut rt, "paused");
    f.clock.store(T0 + MIN, Ordering::SeqCst);
    f.tick();
    sync(&mut rt, &f);
    assert!(rt.state.snapshot().unwrap().paused);
    rt.click_by_role("button", "Resume");
    sync(&mut rt, &f);
    assert_eq!(
        rt.state.snapshot().unwrap().deadline_ms,
        deadline.map(|d| d + MIN)
    );
    rt.click_by_role("button", "← Today");
    assert_eq!(rt.state.surface, Surface::Today);
}

#[test]
fn quick_entry_keeps_the_chosen_list_state_and_active_focus() {
    let (mut rt, f) = start((720., 464.));
    let jot = |rt: &mut Runtime<Window>, title: &str| {
        rt.click_by_role("textbox", "Quick add");
        key(rt, rune::Key::Text(title.into()));
        key(rt, rune::Key::Enter);
        sync(rt, &f);
    };
    jot(&mut rt, "Draft outline");
    rt.click_by_role("button", "Show list");
    sync(&mut rt, &f);
    rt.click_by_role("button", "Play Draft outline");
    sync(&mut rt, &f);
    let deadline = rt.state.snapshot().unwrap().deadline_ms.unwrap();
    rt.click_by_role("button", "Hide list");
    sync(&mut rt, &f);

    jot(&mut rt, "Read notes");
    assert!(!rt.elements().iter().any(|e| e.role == "list"));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("2 open"))
    );
    rt.focus_by_role("button", "Show list");
    key(&mut rt, rune::Key::Enter);
    sync(&mut rt, &f);
    rt.find_by_role("button", "Play Read notes").unwrap();
    jot(&mut rt, "Check references");
    advance(&f, 4000);
    sync(&mut rt, &f);
    rt.find_by_role("button", "Hide list").unwrap();
    rt.find_by_role("button", "Play Check references").unwrap();
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Focusing"))
    );
    let s = rt.state.snapshot().unwrap();
    assert_eq!(s.task_title.as_deref(), Some("Draft outline"));
    assert_eq!(s.deadline_ms, Some(deadline));
    assert!(!s.paused);
}

#[test]
fn notebook_play_preserves_pointer_and_keyboard_focus_visibility() {
    let (mut rt, f) = start((1100., 700.));
    for title in ["Read notes", "Draft outline"] {
        rt.state.dispatch(Event::Engine(Command::TaskCreate(
            work_time_core::commands::TaskCreateArgs {
                title: title.into(),
                estimate: None,
            },
        )));
    }
    sync(&mut rt, &f);
    rt.click_by_role("button", "Show list");
    sync(&mut rt, &f);
    rt.click_by_role("button", "Play Read notes");
    sync(&mut rt, &f);
    assert_eq!(
        rt.state.snapshot().unwrap().task_title.as_deref(),
        Some("Read notes")
    );
    assert!(!rt.elements().iter().any(|e| e.focus_visible));

    key(&mut rt, rune::Key::Tab);
    assert!(rt.elements().iter().any(|e| {
        e.focus_visible && e.accessible_name.as_deref() == Some("Play Draft outline")
    }));
    key(&mut rt, rune::Key::Enter);
    sync(&mut rt, &f);
    assert_eq!(
        rt.state.snapshot().unwrap().task_title.as_deref(),
        Some("Draft outline")
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.role == "list" && e.focus_visible)
    );
}

#[test]
fn compact_notebook_keeps_the_focused_duplicate_clear_of_the_scroll_edges() {
    let (mut rt, f) = start((720., 464.));
    for _ in 0..5 {
        rt.state.dispatch(Event::Engine(Command::TaskCreate(
            work_time_core::commands::TaskCreateArgs {
                title: "Read notes".into(),
                estimate: Some(3),
            },
        )));
    }
    sync(&mut rt, &f);
    rt.click_by_role("button", "Show list");
    sync(&mut rt, &f);
    key(&mut rt, rune::Key::Tab);
    for _ in 0..5 {
        key(&mut rt, rune::Key::Tab);
        sync(&mut rt, &f);
        let play = rt.elements().into_iter().find(|e| e.focus_visible).unwrap();
        assert_eq!(play.accessible_name.as_deref(), Some("Play Read notes"));
        let [_, top, _, height] = rect(&rt, "scene/tasks");
        let [_, y, width, h] = play.rect;
        assert!(width >= 44. && h >= 44.);
        assert!(
            y >= top + 2. && y + h <= top + height - 2.,
            "Play {y}..{} crowds the list edges {top}..{}",
            y + h,
            top + height
        );
    }
    let expected = rt
        .state
        .snapshot()
        .unwrap()
        .tasks
        .last()
        .unwrap()
        .id
        .clone();
    key(&mut rt, rune::Key::Enter);
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().task_id, Some(expected));
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.accessible_name.as_deref() == Some("Play Read notes"))
            .count(),
        4
    );
}

#[test]
fn notebook_play_uses_the_next_category_then_waits_for_a_manual_break() {
    let (mut rt, f) = start((1100., 660.));
    capture(&mut rt, "ready");
    rt.click_by_role("button", "General");
    sync(&mut rt, &f);
    capture(&mut rt, "category");
    rt.click_by_role("textbox", "Category");
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("a".into()),
        mods: rune::Mods {
            ctrl: true,
            ..Default::default()
        },
    });
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Writing".into()),
        mods: Default::default(),
    });
    rt.click_by_role("button", "Save category");
    sync(&mut rt, &f);
    rt.state.dispatch(Event::Engine(Command::TaskCreate(
        work_time_core::commands::TaskCreateArgs {
            title: "Draft outline".into(),
            estimate: None,
        },
    )));
    sync(&mut rt, &f);
    rt.click_by_role("button", "Show list");
    sync(&mut rt, &f);
    rt.click_by_role("button", "Play Draft outline");
    sync(&mut rt, &f);
    let s = rt.state.snapshot().unwrap();
    assert_eq!(s.session_category.as_deref(), Some("Writing"));
    assert_eq!(s.task_title.as_deref(), Some("Draft outline"));
    capture(&mut rt, "playing");
    advance(&f, 25 * MIN);
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "focusOver");
    assert_eq!(dial(&rt).as_deref(), Some("25:00"));
    capture(&mut rt, "done");
    rt.click_by_role("button", "Start 5-minute break");
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "break");
    assert_eq!(dial(&rt).as_deref(), Some("05:00"));
    capture(&mut rt, "break");
    assert!(
        rt.find_by_role("button", "Play Draft outline")
            .unwrap()
            .disabled
    );
    assert!(rt.find_by_role("button", "On break").unwrap().disabled);
}

fn key(rt: &mut Runtime<Window>, key: rune::Key) {
    rt.key(rune::KeyEvent {
        key,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
}

fn opacity(rt: &Runtime<Window>, key: &str) -> f32 {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap()
        .opacity
}

#[test]
fn switching_mid_focus_is_interruptible_and_does_not_replace_a_draft_or_move_controls() {
    let (mut rt, f) = start((720., 464.));
    assert!(!rt.animating());
    rt.state.dispatch(Event::Engine(Command::TaskCreate(
        work_time_core::commands::TaskCreateArgs {
            title: "Line edits".into(),
            estimate: None,
        },
    )));
    sync(&mut rt, &f);
    rt.click_by_role("button", "Show list");
    sync(&mut rt, &f);
    rt.click_by_role("button", "Play Line edits");
    sync(&mut rt, &f);
    let s = rt.state.snapshot().unwrap();
    let before = (s.session_id.clone(), s.task_id.clone(), s.deadline_ms);
    let pause = rt.find_by_role("button", "Pause").unwrap().rect;
    rt.click_by_role("textbox", "Quick add");
    key(&mut rt, rune::Key::Text("Next draft".into()));
    rt.click("scene/scenery-trigger");
    sync(&mut rt, &f);
    capture(&mut rt, "picker");
    key(&mut rt, rune::Key::Down);
    key(&mut rt, rune::Key::Enter);
    f.flush();
    for _ in 0..6 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.state.snapshot().unwrap().scenery, "coast");
    let middle = opacity(&rt, "scene/coast");
    assert!(middle > 0. && middle < 1., "{middle}");
    capture(&mut rt, "fading");
    rt.state
        .dispatch(Event::Engine(Command::SetScenery(SceneryArgs {
            scenery: "pines".into(),
        })));
    f.flush();
    rt.frame(1. / 60.);
    assert!((opacity(&rt, "scene/coast") - middle).abs() < 0.2);
    sync(&mut rt, &f);
    assert_eq!(opacity(&rt, "scene/pines"), 1.);
    let s = rt.state.snapshot().unwrap();
    assert_eq!(
        before,
        (s.session_id.clone(), s.task_id.clone(), s.deadline_ms)
    );
    assert_eq!(pause, rt.find_by_role("button", "Pause").unwrap().rect);
    capture(&mut rt, "switched");
    rt.click_by_role("button", "Add to Today");
    sync(&mut rt, &f);
    assert!(
        rt.state
            .snapshot()
            .unwrap()
            .tasks
            .iter()
            .any(|t| t.title == "Next draft")
    );
}

#[test]
fn reduced_motion_switches_at_once_and_the_sun_tracks_only_the_session_clock() {
    let (mut rt, f) = start((1200., 700.));
    rt.set_system_reduced_motion(true);
    key(&mut rt, rune::Key::Text(" ".into()));
    sync(&mut rt, &f);
    let sunrise = rt.find("scene/sun").unwrap();
    rt.click("scene/scenery-trigger");
    sync(&mut rt, &f);
    rt.click("scene/scenery-option-coast");
    f.flush();
    rt.frame(1. / 60.);
    assert_eq!(opacity(&rt, "scene/coast"), 1.);
    assert_eq!(opacity(&rt, "scene/hills"), 0.);
    advance(&f, 12 * MIN + 30_000);
    sync(&mut rt, &f);
    let noon = rt.find("scene/sun").unwrap();
    assert!(noon.0 > sunrise.0 && noon.1 < sunrise.1);
    rt.click_by_role("button", "Pause");
    sync(&mut rt, &f);
    advance(&f, MIN);
    sync(&mut rt, &f);
    assert_eq!(rt.find("scene/sun"), Some(noon));
    assert_eq!(dial(&rt).as_deref(), Some("12:30"));
    assert!(!rt.animating());
}

/// What Scene's own dial reads (the bar beside it shows the same clock).
fn dial(rt: &Runtime<Window>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("scene/dial"))
        .and_then(|e| e.label)
}

fn rect(rt: &Runtime<Window>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap()
        .rect
}

#[test]
fn resizing_with_a_full_notebook_leaves_the_clock_and_buttons_clear() {
    let (mut rt, f) = start((1200., 700.));
    for n in 0..5 {
        rt.state.dispatch(Event::Engine(Command::TaskCreate(
            work_time_core::commands::TaskCreateArgs {
                title: format!("{n} {}", "W".repeat(115)),
                estimate: Some(3),
            },
        )));
    }
    sync(&mut rt, &f);
    rt.click_by_role("button", "Show list");
    sync(&mut rt, &f);
    rt.click_by_role("button", "Start focus");
    sync(&mut rt, &f);
    for (w, h) in [
        (720., 464.),
        (800., 550.),
        (900., 620.),
        (1200., 700.),
        (720., 900.),
    ] {
        rt.set_viewport((w, h + crate::app::BAR_HEIGHT), 1.);
        sync(&mut rt, &f);
        let [_, y, _, height] = rect(&rt, "scene/primary");
        let [_, book, _, _] = rect(&rt, "scene/notebook");
        let h = h + crate::app::BAR_HEIGHT;
        capture(&mut rt, &format!("resize-{h}"));
        assert!(
            y + height + 6. <= book,
            "{w} x {h}: controls {} vs notebook {book}",
            y + height
        );
        let [x, _, width, _] = rect(&rt, "scene/dial");
        assert!(
            x > 166. && x + width < w,
            "room for scenery menu {w} x {h}: {x} {width}"
        );
        let [x, y, width, height] = rect(&rt, "scene/add");
        assert!(x + width <= w && y + height <= h);
    }
}

#[test]
fn changing_a_running_category_and_reassigning_play_preserve_the_deadline_and_session() {
    let (mut rt, f) = start((900., 620.));
    rt.click_by_role("button", "Start focus");
    sync(&mut rt, &f);
    let s = rt.state.snapshot().unwrap();
    let before = (s.session_id.clone(), s.deadline_ms);
    rt.click_by_role("button", "General");
    sync(&mut rt, &f);
    key(&mut rt, rune::Key::Escape);
    sync(&mut rt, &f);
    assert!(rt.find("scene/editor").is_none());
    rt.click_by_role("button", "General");
    sync(&mut rt, &f);
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("a".into()),
        mods: rune::Mods {
            ctrl: true,
            ..Default::default()
        },
    });
    key(&mut rt, rune::Key::Text("Editing".into()));
    key(&mut rt, rune::Key::Enter);
    sync(&mut rt, &f);
    assert_eq!(
        rt.state.snapshot().unwrap().session_category.as_deref(),
        Some("Editing")
    );
    rt.click_by_role("textbox", "Quick add");
    key(&mut rt, rune::Key::Text("Read aloud".into()));
    key(&mut rt, rune::Key::Enter);
    key(&mut rt, rune::Key::Enter);
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().tasks.len(), 1);
    rt.click_by_role("button", "Show list");
    sync(&mut rt, &f);
    rt.click_by_role("button", "Play Read aloud");
    sync(&mut rt, &f);
    let s = rt.state.snapshot().unwrap();
    assert_eq!(s.task_title.as_deref(), Some("Read aloud"));
    assert_eq!(s.session_category.as_deref(), Some("Editing"));
    assert_eq!(before, (s.session_id.clone(), s.deadline_ms));
}

#[test]
fn invalid_jots_never_create_a_task_and_an_away_gap_disables_the_timer() {
    let (mut rt, f) = start((720., 464.));
    rt.click_by_role("textbox", "Quick add");
    key(&mut rt, rune::Key::Text("x".repeat(121)));
    key(&mut rt, rune::Key::Enter);
    sync(&mut rt, &f);
    assert!(rt.state.snapshot().unwrap().tasks.is_empty());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Keep the title under 120 characters."))
    );
    rt.click_by_role("button", "Start focus");
    sync(&mut rt, &f);
    f.clock.store(T0 + 3 * MIN, Ordering::SeqCst);
    f.tick();
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "gapPending");
    let primary = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("scene/primary"))
        .unwrap();
    assert_eq!(primary.label.as_deref(), Some("Answer first"));
    assert!(primary.disabled);
    rt.find_by_role("button", "Keep it as focus").unwrap();
    assert!(
        rt.state
            .scene
            .primary(rt.state.snapshot().unwrap())
            .is_none()
    );
}

#[test]
fn completion_offers_an_alternative_to_break_and_a_finished_break_does_not_restart() {
    let (mut rt, f) = start((720., 464.));
    rt.click_by_role("button", "Start focus");
    sync(&mut rt, &f);
    advance(&f, 25 * MIN);
    sync(&mut rt, &f);
    rt.click_by_role("button", "Start next focus");
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "focus");
    advance(&f, 25 * MIN);
    sync(&mut rt, &f);
    rt.click_by_role("button", "Start 5-minute break");
    sync(&mut rt, &f);
    advance(&f, 5 * MIN);
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "breakOver");
    assert_eq!(dial(&rt).as_deref(), Some("25:00"));
    rt.find_by_role("button", "Start focus").unwrap();
}

fn fresh(f: &Driver) -> work_time_core::model::Snapshot {
    f.timer()
        .read_wait(|e, now| e.snapshot(now))
        .unwrap()
        .unwrap()
}

fn focus_on_task(rt: &mut Runtime<Window>, f: &Driver, title: &str) {
    rt.state.dispatch(Event::Engine(Command::TaskCreate(
        work_time_core::commands::TaskCreateArgs {
            title: title.into(),
            estimate: None,
        },
    )));
    sync(rt, f);
    rt.click_by_role("button", "Show list");
    sync(rt, f);
    rt.click_by_role("button", &format!("Play {title}"));
    sync(rt, f);
}

#[test]
fn scene_stop_ends_a_running_focus_as_partial_credit() {
    let (mut rt, f) = start((1100., 720.));
    focus_on_task(&mut rt, &f, "Plan launch checklist");
    advance(&f, 5 * MIN);
    sync(&mut rt, &f);
    rt.click_by_role("button", "Finish now (partial)");
    sync(&mut rt, &f);
    let s = rt.state.snapshot().unwrap();
    assert_eq!(s.phase, "idle");
    assert_eq!(s.today.pomodoros, 0);
    assert!(rt.find_by_role("button", "Finish now (partial)").is_err());
    let saved = fresh(&f);
    let task = saved
        .tasks
        .iter()
        .find(|t| t.title == "Plan launch checklist")
        .unwrap();
    assert_eq!(
        (task.pomodoros, task.focus_ms, task.partial_ms),
        (0, 5 * MIN, 5 * MIN)
    );
}

#[test]
fn scene_stop_while_paused_counts_only_running_time() {
    let (mut rt, f) = start((1100., 720.));
    focus_on_task(&mut rt, &f, "Plan launch checklist");
    advance(&f, 5 * MIN);
    sync(&mut rt, &f);
    rt.click_by_role("button", "Pause");
    sync(&mut rt, &f);
    advance(&f, 4 * MIN);
    sync(&mut rt, &f);
    assert!(rt.state.snapshot().unwrap().paused);
    rt.click_by_role("button", "Finish now (partial)");
    sync(&mut rt, &f);
    let s = rt.state.snapshot().unwrap();
    assert_eq!(s.phase, "idle");
    assert_eq!(s.today.pomodoros, 0);
    let saved = fresh(&f);
    let task = saved
        .tasks
        .iter()
        .find(|t| t.title == "Plan launch checklist")
        .unwrap();
    assert_eq!(
        (task.pomodoros, task.focus_ms, task.partial_ms),
        (0, 5 * MIN, 5 * MIN)
    );
}

#[test]
fn scene_stop_is_absent_outside_a_running_or_paused_focus() {
    let (mut rt, f) = start((1100., 720.));
    assert!(rt.find_by_role("button", "Finish now (partial)").is_err());
    rt.click_by_role("button", "Start focus");
    sync(&mut rt, &f);
    assert!(rt.find_by_role("button", "Finish now (partial)").is_ok());
    advance(&f, 25 * MIN);
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "focusOver");
    assert!(rt.find_by_role("button", "Finish now (partial)").is_err());
    rt.click_by_role("button", "Start 5-minute break");
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "break");
    assert!(rt.find_by_role("button", "Finish now (partial)").is_err());
}

#[test]
fn space_pauses_scene_and_activates_a_focused_stop() {
    let (mut rt, f) = start((1100., 720.));
    rt.state.dispatch(Event::Engine(Command::TaskCreate(
        work_time_core::commands::TaskCreateArgs {
            title: "Plan launch checklist".into(),
            estimate: None,
        },
    )));
    sync(&mut rt, &f);
    let task_id = rt.state.snapshot().unwrap().tasks[0].id.clone();
    rt.state
        .dispatch(Event::Engine(Command::StartFocus(StartFocusArgs {
            task_id: Some(task_id),
            category: None,
        })));
    sync(&mut rt, &f);
    key(&mut rt, rune::Key::Text(" ".into()));
    sync(&mut rt, &f);
    assert!(rt.state.snapshot().unwrap().paused);
    assert_eq!(rt.state.snapshot().unwrap().phase, "focus");
    key(&mut rt, rune::Key::Text(" ".into()));
    sync(&mut rt, &f);
    assert!(!rt.state.snapshot().unwrap().paused);
    rt.focus_by_role("button", "Finish now (partial)");
    sync(&mut rt, &f);
    key(&mut rt, rune::Key::Text(" ".into()));
    sync(&mut rt, &f);
    assert_eq!(rt.state.snapshot().unwrap().phase, "idle");
}
