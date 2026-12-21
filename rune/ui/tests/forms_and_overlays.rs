//! The quick-add, the effort select, the view switch, the confirm dialog and toasts, driven the
//! way a person drives them. Expectations come from design/design.md (list-to-focus flow, the
//! keyboard and focus standard, "Added to Today · timer untouched").

mod support;

use rune::{Cx, El, Key, TextEdit, Tx, col, row};
use support::*;
use wt_ui::{
    Button, Choice, ConfirmDialog, PickList, Segment, SelectState, TextField, Toast, Ui,
    ViewSwitch, add_button, toasts, with_layer,
};

#[derive(Default)]
struct App {
    task: TextEdit,
    tasks: Vec<String>,
    error: Option<String>,
    effort: String,
    menu: SelectState,
    view: usize,
    paused_clock: bool,
    confirm: bool,
    discarded: u32,
    behind: u32,
    toast: Option<String>,
    undone: u32,
}

fn add(s: &mut App, _: &mut Tx) {
    let title = s.task.text.trim().to_owned();
    if title.is_empty() {
        s.error = Some("Type a to-do first, then add it.".into());
        return;
    }
    s.tasks.push(title);
    s.task.clear();
    s.error = None;
    s.toast = Some("Added to Today · timer untouched".into());
}

fn view(s: &App, cx: &mut Cx<App>) -> El {
    let ui = Ui::install(cx);
    let mut layer = Vec::new();
    let effort = PickList::new("effort", "Effort", |s: &mut App| &mut s.menu)
        .choice(Choice::new("1", "1 pomodoro"))
        .choice(Choice::new("2", "2 pomodoros"))
        .choice(Choice::new("3", "3 pomodoros"))
        .current(Some(s.effort.clone()))
        .build(&ui, &s.menu, &mut layer, |s: &mut App, id, _| {
            s.effort = id.to_owned()
        });
    let field = TextField::new("qa", "Add a to-do", |s: &mut App| &mut s.task)
        .placeholder("Add a to-do…")
        .on_submit(add)
        .trailing(effort)
        .trailing(add_button(&ui, "add", !s.task.text.trim().is_empty(), add))
        .error(s.error.clone())
        .build(&ui, &s.task);
    let views = ViewSwitch::new("views", "View")
        .segment(Segment::new("today", "Today"))
        .segment(
            Segment::new("scene", "Scene")
                .clock(Some("15:59"))
                .clock_paused(s.paused_clock),
        )
        .segment(Segment::new("history", "History"))
        .selected(s.view)
        .build(&ui, cx, |s: &mut App, i| s.view = i);
    ConfirmDialog::new(
        "discard",
        "Discard this focus?",
        "It won’t count toward today.",
        "Discard",
    )
    .destructive()
    .return_focus_to("open")
    .build(
        &ui,
        s.confirm,
        &mut layer,
        |s: &mut App| s.confirm = false,
        |s: &mut App| {
            s.confirm = false;
            s.discarded += 1;
        },
    );
    let items: Vec<Toast<'_>> = s
        .toast
        .iter()
        .map(|m| Toast {
            key: "t",
            message: m,
            action: Some("Undo"),
        })
        .collect();
    layer.push(toasts(&ui, &items, 24.0, |s: &mut App, _: &str, _| {
        s.undone += 1;
        s.toast = None;
    }));
    let base = col()
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(16.0)
        .child(views)
        .child(field)
        .child(
            row()
                .gap(8.0)
                .child(
                    Button::new("open", "Discard")
                        .danger()
                        .on_press(|s: &mut App| s.confirm = true)
                        .build(&ui),
                )
                .child(
                    Button::new("behind", "Behind")
                        .quiet()
                        .on_press(|s: &mut App| s.behind += 1)
                        .build(&ui),
                ),
        );
    with_layer(base, layer)
}

fn app() -> App {
    App {
        effort: "1".into(),
        ..App::default()
    }
}

#[test]
fn typing_a_to_do_and_pressing_return_adds_it_and_clears_the_field() {
    let mut rt = runtime(app(), view, (900.0, 600.0));
    click(&mut rt, "qa-input");
    type_text(&mut rt, "Water the plants");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.tasks, vec!["Water the plants".to_string()]);
    assert_eq!(
        rt.state.task.text, "",
        "the field is ready for the next one"
    );
    assert_eq!(
        rt.state.toast.as_deref(),
        Some("Added to Today · timer untouched")
    );
}

#[test]
fn adding_nothing_explains_why_instead_of_adding_a_blank_row() {
    let mut rt = runtime(app(), view, (900.0, 600.0));
    click(&mut rt, "add");
    assert!(rt.state.tasks.is_empty());
    let node = a11y_node(&rt, "Type a to-do first, then add it.").expect("the reason is announced");
    assert!(
        node.to_string().contains("assertive"),
        "it is read out at once: {node}"
    );
    click(&mut rt, "qa-input");
    type_text(&mut rt, "Call the bank");
    click(&mut rt, "add");
    assert_eq!(rt.state.tasks, vec!["Call the bank".to_string()]);
    assert!(
        rt.state.error.is_none(),
        "the error clears once something is added"
    );
}

#[test]
fn the_effort_menu_opens_picks_with_arrows_and_return_and_hands_focus_back() {
    let mut rt = runtime(app(), view, (900.0, 600.0));
    click(&mut rt, "effort-trigger");
    assert!(rt.state.menu.is_open(), "a click opens the menu");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.effort, "2",
        "Down then Return picks the next effort"
    );
    assert!(!rt.state.menu.is_open(), "picking closes the menu");
    let f = focused(&rt).expect("focus goes back");
    assert_eq!(f.key.as_deref(), Some("effort-trigger"));

    space(&mut rt);
    assert!(rt.state.menu.is_open(), "Space on the trigger reopens it");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.menu.is_open(), "Escape closes without choosing");
    assert_eq!(rt.state.effort, "2");
    assert_eq!(focused(&rt).unwrap().key.as_deref(), Some("effort-trigger"));
}

#[test]
fn arrows_move_the_view_switch_and_the_indicator_follows() {
    let mut rt = runtime(app(), view, (900.0, 600.0));
    press(&mut rt, Key::Tab);
    let f = focused(&rt).unwrap();
    assert_eq!(
        f.name.as_deref(),
        Some("Today"),
        "Tab enters at the selected segment"
    );
    assert!(has_state(&a11y_node(&rt, "Today").unwrap(), "checked"));
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.view, 1, "Right selects Scene");
    assert!(has_state(&a11y_node(&rt, "Scene").unwrap(), "checked"));
    settle(&mut rt);
    let ind = rect(&rt, "indicator");
    let scene = rect(&rt, "views-item-1");
    assert!(
        (ind[0] - scene[0]).abs() < 0.5 && (ind[2] - scene[2]).abs() < 0.5,
        "the paper indicator sits under Scene: {ind:?} vs {scene:?}"
    );
    press(&mut rt, Key::Tab);
    assert_ne!(
        focused(&rt).and_then(|f| f.name).as_deref(),
        Some("History"),
        "Tab leaves the group instead of walking every segment"
    );
}

#[test]
fn the_view_switch_fills_a_narrow_window_with_touch_sized_segments() {
    let wide = runtime(app(), view, (1280.0, 600.0));
    let compact = runtime(app(), view, (840.0, 600.0));
    let stacked = runtime(app(), view, (720.0, 520.0));
    let narrow = runtime(app(), view, (390.0, 700.0));
    let [_, _, ww, wh] = rect(&wide, "views");
    let [_, _, cw, _] = rect(&compact, "views");
    let [_, _, sw, _] = rect(&stacked, "views");
    let [_, _, nw, nh] = rect(&narrow, "views");
    assert!(
        ww < 600.0 && cw < ww,
        "on wide and compact windows it hugs its segments ({ww}pt, {cw}pt)"
    );
    assert!(
        (wh - 38.0).abs() < 0.5,
        "32pt segments in a 3pt well ({wh}pt)"
    );
    assert!(
        (sw - (720.0 - 32.0)).abs() < 0.5,
        "at 720 it spans the content width ({sw}pt)"
    );
    assert!(
        (nw - (390.0 - 32.0)).abs() < 0.5,
        "at 390 it spans the content width ({nw}pt)"
    );
    assert!(
        (nh - 50.0).abs() < 0.5,
        "44pt segments for fingers ({nh}pt)"
    );
    let shows_clock = |rt: &rune::Runtime<App>| {
        a11y_node(rt, "15:59").is_some_and(|n| n["bounds"][2].as_f64().unwrap_or(0.0) > 0.0)
    };
    for (name, rt) in [
        ("wide", &wide),
        ("compact", &compact),
        ("stacked", &stacked),
        ("narrow", &narrow),
    ] {
        assert!(
            shows_clock(rt),
            "the {name} bar shows the live clock beside Scene"
        );
        let scene = rect(rt, "views-item-1");
        let clock = a11y_node(rt, "15:59").unwrap();
        let bounds = clock["bounds"].as_array().unwrap();
        let (x, w) = (
            bounds[0].as_f64().unwrap() as f32,
            bounds[2].as_f64().unwrap() as f32,
        );
        assert!(
            x >= scene[0] - 0.5 && x + w <= scene[0] + scene[2] + 0.5,
            "the {name} clock stays inside its Scene segment ({x}..{} in {}..{})",
            x + w,
            scene[0],
            scene[0] + scene[2]
        );
    }
}

#[test]
fn a_paused_clock_keeps_the_remaining_time_and_shows_the_pause_glyph() {
    let mut state = app();
    state.paused_clock = true;
    let rt = runtime(state, view, (840.0, 600.0));
    let node =
        a11y_node(&rt, "Paused, 15:59 left").expect("paused clock is named for assistive tech");
    assert!(node["bounds"][2].as_f64().unwrap_or(0.0) > 0.0);
    assert!(
        a11y_node(&rt, "15:59").is_none(),
        "a paused clock is not announced as running"
    );
    let [_, _, w, h] = rect(&rt, "views-clock-1-pause");
    assert!(w > 0.0 && h > 0.0, "the pause glyph is drawn ({w}x{h})");
}

#[test]
fn the_confirm_dialog_starts_on_the_safe_choice_traps_focus_and_escape_cancels() {
    let mut rt = runtime(app(), view, (900.0, 600.0));
    click(&mut rt, "open");
    assert!(rt.state.confirm);
    assert_eq!(
        focused(&rt).unwrap().name.as_deref(),
        Some("Cancel"),
        "focus starts on Cancel"
    );
    for _ in 0..4 {
        press(&mut rt, Key::Tab);
        let name = focused(&rt).and_then(|f| f.name).unwrap_or_default();
        assert!(
            name == "Cancel" || name == "Discard",
            "Tab stays inside the dialog, got {name:?}"
        );
    }
    click(&mut rt, "behind");
    assert_eq!(rt.state.behind, 0, "the page behind can't be pressed");
    press(&mut rt, Key::Escape);
    assert!(!rt.state.confirm, "Escape cancels");
    assert_eq!(rt.state.discarded, 0, "and discards nothing");
    settle(&mut rt);
    assert_eq!(
        focused(&rt).and_then(|f| f.key).as_deref(),
        Some("open"),
        "focus returns to the button that opened it"
    );

    click(&mut rt, "open");
    click(&mut rt, "discard-confirm");
    assert_eq!(rt.state.discarded, 1, "the red button confirms");
}

#[test]
fn a_toast_is_announced_its_action_works_and_it_never_blocks_the_page() {
    let mut rt = runtime(
        App {
            toast: Some("Added to Today · timer untouched".into()),
            ..app()
        },
        view,
        (900.0, 600.0),
    );
    let node =
        a11y_node(&rt, "Added to Today · timer untouched").expect("toast text is in the tree");
    let _ = node;
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("polite"), "the toast is a polite live region");
    click(&mut rt, "behind");
    assert_eq!(
        rt.state.behind, 1,
        "controls under the toast layer still work"
    );
    click(&mut rt, "toast-t-action");
    assert_eq!(rt.state.undone, 1, "Undo runs");
    assert!(rt.state.toast.is_none());
}
