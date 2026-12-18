//! The marks a person reads at a glance: clocks that hold still while they count, effort pips that
//! stay compact and quiet for screen readers, and controls that grow to 44pt for a finger.

mod support;

use rune::{App, AppSpec, Cx, El, Env, Runtime, col, row, text};
use support::{a11y_node, rect, settle};
use wt_ui::typography::{self as ty, FAMILIES, FONTS};
use wt_ui::{Choice, PickList, SelectState, Tactile, TactileButton, Ui, clock, effort_chip, pips};

fn with_fonts<S: Default + 'static>(view: fn(&S, &mut Cx<S>) -> El) -> Runtime<S> {
    let mut rt = App::new(AppSpec {
        fonts: FONTS,
        families: FAMILIES,
        ..AppSpec::new("test", (900.0, 700.0), S::default, view)
    })
    .headless_runtime((900.0, 700.0), Env::new(false, 1.0));
    settle(&mut rt);
    rt
}

#[derive(Default)]
struct Clocks;

fn clocks(_: &Clocks, _: &mut Cx<Clocks>) -> El {
    let ink = Ui::fixed(900.0, 700.0).c.ink;
    let mut page = col()
        .gap(8.0)
        .child(row().child(clock("11:11", ty::CLOCK_ROW, ink).key("ones")))
        .child(row().child(clock("00:00", ty::CLOCK_ROW, ink).key("zeros")))
        .child(row().child(clock("24:59", ty::scene_timer(700.0), ink).key("big")));
    for d in 0..10 {
        page = page.child(
            row().child(
                text(d.to_string())
                    .font(ty::scene_timer(700.0))
                    .key(format!("digit-{d}")),
            ),
        );
    }
    page
}

#[test]
fn a_running_clock_keeps_its_width_as_the_digits_change() {
    let rt = with_fonts(clocks);
    let (ones, zeros) = (rect(&rt, "ones"), rect(&rt, "zeros"));
    assert!(
        (ones[2] - zeros[2]).abs() < 0.01,
        "11:11 and 00:00 take the same width in bundled Fredoka: {} vs {}",
        ones[2],
        zeros[2]
    );
    let cell = ty::scene_timer(700.0).size * wt_ui::display::DIGIT_EM;
    for d in 0..10 {
        let w = rect(&rt, &format!("digit-{d}"))[2];
        assert!(
            w > 0.0 && w <= cell,
            "digit {d} ({w}pt) fits its {cell}pt cell"
        );
    }
    assert!(
        a11y_node(&rt, "24:59").is_some(),
        "a screen reader hears the time once, not digit by digit"
    );
}

#[derive(Default)]
struct Effort;

fn effort(_: &Effort, cx: &mut Cx<Effort>) -> El {
    let ui = Ui::install(cx);
    row()
        .gap(6.0)
        .child(pips(&ui, 3, 30).key("pips"))
        .child(effort_chip(&ui, 3, 30))
}

#[test]
fn a_huge_estimate_shows_twelve_pips_and_is_announced_once_by_the_chip() {
    let rt = with_fonts(effort);
    let pips = rect(&rt, "pips");
    assert!(
        (pips[2] - (12.0 * 9.0 + 11.0 * 3.0)).abs() < 0.5,
        "30 planned draws 12 dots, as the current app caps them ({}pt)",
        pips[2]
    );
    let a11y = rt.accessibility_json().to_string();
    assert_eq!(
        a11y.matches("3 of 30 pomodoros done").count(),
        1,
        "the chip says the count; the pips stay out of the reading order"
    );
}

#[derive(Default)]
struct Touch {
    menu: SelectState,
}

fn touch(s: &Touch, cx: &mut Cx<Touch>) -> El {
    let mut ui = Ui::install(cx);
    ui.hover_none = true;
    let mut layer = Vec::new();
    let effort = PickList::new("effort", "Effort", |s: &mut Touch| &mut s.menu)
        .choice(Choice::new("1", "1 pomodoro"))
        .choice(Choice::new("2", "2 pomodoros"))
        .current(Some("1"))
        .build(&ui, &s.menu, &mut layer, |_: &mut Touch, _, _| {});
    let base = col()
        .gap(12.0)
        .child(effort)
        .child(TactileButton::new("go", Tactile::Go, "Scene").build(&ui));
    wt_ui::with_layer(base, layer)
}

#[test]
fn on_a_touch_screen_the_scene_button_and_effort_options_are_44pt_tall() {
    let mut rt = with_fonts(|_: &Touch, cx| {
        touch(
            &Touch {
                menu: SelectState::with_open(true),
            },
            cx,
        )
    });
    settle(&mut rt);
    assert!(rect(&rt, "go-tactile")[3] >= 44.0, "the row's Scene button");
    for id in ["1", "2"] {
        let h = rect(&rt, &format!("effort-option-{id}"))[3];
        assert!(h >= 44.0, "effort option {id} is {h}pt tall");
    }
}
