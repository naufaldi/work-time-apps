//! What a person can do with each control, by pointer and by keyboard, and what a screen reader
//! hears. Expected behaviour comes from design/design.md (the keyboard and focus standard).

mod support;

use rune::{Cx, El, Key, col, row};
use support::*;
use wt_ui::{Button, DoneCheckbox, Switch, Tactile, TactileButton, Ui, icons};

#[derive(Default)]
struct Row {
    done: bool,
    notify: bool,
    starts: u32,
    saves: u32,
}

fn row_view(s: &Row, cx: &mut Cx<Row>) -> El {
    let ui = Ui::install(cx);
    col()
        .gap(12.0)
        .padding(20.0)
        .child(
            row()
                .gap(12.0)
                .child(
                    DoneCheckbox::new("done", "Done: Write the report", s.done)
                        .on_toggle(|s: &mut Row| s.done = !s.done)
                        .build(&ui),
                )
                .child(
                    TactileButton::new("play", Tactile::Play, "Start focus on Write the report")
                        .on_press(|s: &mut Row| s.starts += 1)
                        .build(&ui),
                )
                .child(
                    TactileButton::new("play-off", Tactile::Play, "Start focus on Archive")
                        .disabled(true)
                        .on_press(|s: &mut Row| s.starts += 100)
                        .build(&ui),
                ),
        )
        .child(
            Switch::new("notify", "Desktop notifications", s.notify)
                .on_toggle(|s: &mut Row| s.notify = !s.notify)
                .build(&ui),
        )
        .child(
            Switch::new("sync", "Sync across devices", false)
                .disabled(true)
                .on_toggle(|s: &mut Row| s.notify = true)
                .build(&ui),
        )
        .child(
            Button::new("save", "Save")
                .on_press(|s: &mut Row| s.saves += 1)
                .build(&ui),
        )
        .child(
            Button::new("save-off", "Sync now")
                .disabled(true)
                .on_press(|s: &mut Row| s.saves += 100)
                .build(&ui),
        )
}

#[test]
fn clicking_the_done_box_completes_the_task_and_says_so() {
    let mut rt = runtime(Row::default(), row_view, (600.0, 400.0));
    let node = a11y_node(&rt, "Done: Write the report").expect("the box is named for its task");
    assert_eq!(node["role"], "check-box");
    assert!(!has_state(&node, "checked"));

    click(&mut rt, "done");
    assert!(rt.state.done);
    let node = a11y_node(&rt, "Done: Write the report").unwrap();
    assert!(
        has_state(&node, "checked"),
        "a screen reader hears it checked: {node}"
    );

    click(&mut rt, "done");
    assert!(!rt.state.done, "a second click reopens the task");
}

#[test]
fn keyboard_reaches_every_enabled_control_in_order_and_space_activates_it() {
    let mut rt = runtime(Row::default(), row_view, (600.0, 400.0));
    press(&mut rt, Key::Tab);
    let f = focused(&rt).expect("Tab focuses the first control");
    assert_eq!(f.name.as_deref(), Some("Done: Write the report"));
    assert!(
        f.visible,
        "focus that came from the keyboard shows its ring"
    );
    space(&mut rt);
    assert!(rt.state.done, "Space toggles the done box");

    press(&mut rt, Key::Tab);
    assert_eq!(
        focused(&rt).unwrap().name.as_deref(),
        Some("Start focus on Write the report")
    );
    space(&mut rt);
    assert_eq!(rt.state.starts, 1, "Space presses the play button");

    press(&mut rt, Key::Tab);
    let f = focused(&rt).unwrap();
    assert_eq!(
        f.name.as_deref(),
        Some("Desktop notifications"),
        "the disabled play button is skipped"
    );
    assert_eq!(f.role, "switch");
    space(&mut rt);
    assert!(rt.state.notify, "Space flips the switch");
    assert!(has_state(
        &a11y_node(&rt, "Desktop notifications").unwrap(),
        "checked"
    ));

    press(&mut rt, Key::Tab);
    assert_eq!(
        focused(&rt).unwrap().name.as_deref(),
        Some("Save"),
        "the disabled switch is skipped"
    );
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.saves, 1, "Return presses a focused button");

    press(&mut rt, Key::Tab);
    assert_ne!(
        focused(&rt).and_then(|f| f.name).as_deref(),
        Some("Sync now"),
        "the disabled button is skipped"
    );
}

#[test]
fn disabled_controls_ignore_clicks_but_stay_named() {
    let mut rt = runtime(Row::default(), row_view, (600.0, 400.0));
    click(&mut rt, "play-off");
    click(&mut rt, "sync");
    click(&mut rt, "save-off");
    assert_eq!(rt.state.starts, 0);
    assert!(!rt.state.notify);
    assert_eq!(rt.state.saves, 0);
    for name in ["Start focus on Archive", "Sync across devices", "Sync now"] {
        let node = a11y_node(&rt, name).unwrap_or_else(|| panic!("{name} is still announced"));
        assert!(
            has_state(&node, "disabled"),
            "{name} is announced as unavailable: {node}"
        );
    }
}

#[test]
fn only_enabled_buttons_respond_visually_to_hover() {
    let mut rt = runtime(Row::default(), row_view, (600.0, 400.0));
    for name in [
        "Start focus on Write the report",
        "Start focus on Archive",
        "Save",
        "Sync now",
    ] {
        let rest = rt.find_by_role("button", name).unwrap();
        let [x, y, w, h] = rest.rect;
        rt.pointer_move(x + w / 2., y + h / 2.);
        settle(&mut rt);
        let hovered = rt.find_by_role("button", name).unwrap();
        assert_eq!(
            hovered.effective_fill != rest.effective_fill,
            !rest.disabled,
            "{name}"
        );
    }
    assert_eq!((rt.state.starts, rt.state.saves), (0, 0));
}

#[test]
fn a_pointer_press_does_not_show_the_keyboard_focus_ring() {
    let mut rt = runtime(Row::default(), row_view, (600.0, 400.0));
    click(&mut rt, "notify");
    assert!(rt.state.notify);
    if let Some(f) = focused(&rt) {
        assert!(!f.visible, "a clicked control shows no ring");
    }
}

#[test]
fn the_play_button_has_a_name_even_though_it_shows_only_a_glyph() {
    let rt = runtime(Row::default(), row_view, (600.0, 400.0));
    let node =
        a11y_node(&rt, "Start focus on Write the report").expect("icon-only button is named");
    assert_eq!(node["role"], "button");
    let _ = &icons::PLAY;
}

#[test]
fn a_tactile_button_sinks_into_its_lip_while_held() {
    let mut rt = runtime(Row::default(), row_view, (600.0, 400.0));
    let (x, y) = rt.find("play").unwrap();
    let rest = rt.presented("play").map(|p| p.0[1]);
    rt.pointer_down(x, y);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let held = rt.presented("play").map(|p| p.0[1]);
    rt.pointer_up(x, y);
    settle(&mut rt);
    let (rest, held) = (rest.unwrap(), held.unwrap());
    assert!(
        (held - rest - 2.0).abs() < 0.6,
        "the face drops 2pt onto its 3pt lip: {rest} -> {held}"
    );
}
