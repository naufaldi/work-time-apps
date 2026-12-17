//! Root composition: the Work Time window, its header and the surface switch.
//!
//! Each surface body is a [`ScreenView`] in [`SCREENS`]. Feature crates replace the pending
//! bodies through the integration follow-up; the header, switch and keys stay here.

use rune::tok::{TextStyle, motion, type_};
use rune::{AppSpec, Color, Cx, El, KeyEvent, Tx, col, el, hex, row, text};

use crate::wiring::{AppState, Event, Surface, dispatch, key_event};

pub const TITLE: &str = "Work Time";
pub const SIZE: (f32, f32) = (1100.0, 720.0);
pub const MIN_SIZE: (f32, f32) = (720.0, 520.0);

/// A screen body. It reads the root state and changes it only through [`dispatch`].
pub type ScreenView = fn(&AppState, &mut Cx<AppState>) -> El;

/// The body for each surface, in [`Surface::ALL`] order.
pub const SCREENS: [(Surface, ScreenView); 4] = [
    (Surface::Today, |s, cx| {
        pending(s, cx, Surface::Today, "NAU-424")
    }),
    (Surface::Scene, |s, cx| {
        pending(s, cx, Surface::Scene, "NAU-428")
    }),
    (Surface::History, |s, cx| {
        pending(s, cx, Surface::History, "NAU-425")
    }),
    (Surface::Water, |s, cx| {
        pending(s, cx, Surface::Water, "NAU-430")
    }),
];

struct Palette {
    paper: Color,
    surface: Color,
    ink: Color,
    soft: Color,
    track: Color,
    kbd: Color,
    pip: Color,
}

fn palette() -> Palette {
    let c = |h: &str| hex(h).unwrap_or(Color::BLACK);
    Palette {
        paper: c("#f6f2e9"),
        surface: c("#fffdf8"),
        ink: c("#17171c"),
        soft: c("#69655b"),
        track: c("#ece6d8"),
        kbd: c("#e2dacb"),
        pip: c("#ef4f35"),
    }
}

const BRAND: TextStyle = TextStyle::new(15.0, 700.0);
const SWITCH: TextStyle = TextStyle::new(14.0, 650.0);
const KBD: TextStyle = TextStyle::new(11.0, 600.0);
const HEADING: TextStyle = TextStyle::new(22.0, 700.0);

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let p = palette();
    col()
        .key("app")
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(header(s, &p))
        .child(body(s, cx))
}

fn header(s: &AppState, p: &Palette) -> El {
    let brand = row()
        .key("brand")
        .items_center()
        .gap(8.0)
        .child(el().size(12.0, 12.0).radius(6.0).fill(p.pip).a11y_hidden())
        .child(text(TITLE).font(BRAND).color(p.ink));
    row()
        .key("bar")
        .role("toolbar")
        .label("Work Time")
        .w_full()
        .h(56.0)
        .px(18.0)
        .gap(14.0)
        .items_center()
        .child(brand)
        .child(switch(s, p))
}

fn switch(s: &AppState, p: &Palette) -> El {
    let mut group = row()
        .key("nav")
        .role("radiogroup")
        .label("Surface")
        .gap(2.0)
        .padding(3.0)
        .radius(999.0)
        .fill(p.track)
        .motion(motion::SNAPPY);
    for surface in Surface::ALL {
        let on = s.surface == surface;
        let mut item = el()
            .key(surface.nav_key())
            .role("radio")
            .label(surface.label())
            .checked(on)
            .focusable(true)
            .px(16.0)
            .h(32.0)
            .gap(8.0)
            .items_center()
            .radius(999.0)
            .fill(if on { p.surface } else { p.track })
            .on_press(move |s: &mut AppState| {
                dispatch(s, Event::Navigate(surface));
            })
            .child(
                text(surface.label())
                    .font(SWITCH)
                    .color(if on { p.ink } else { p.soft }),
            );
        if surface == Surface::Today {
            item = item.child(
                el().px(6.0)
                    .h(20.0)
                    .items_center()
                    .radius(5.0)
                    .fill(if on { p.track } else { p.kbd })
                    .a11y_hidden()
                    .child(text("T").font(KBD).color(p.ink)),
            );
        }
        group = group.child(item);
    }
    group
}

fn body(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let screen = SCREENS
        .iter()
        .find(|(surface, _)| *surface == s.surface)
        .map(|(_, view)| *view)
        .unwrap_or(SCREENS[0].1);
    col()
        .key("body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(screen(s, cx))
}

/// Shown until the feature crate for a surface is wired in. It names the tracking issue so a
/// build never presents an unfinished surface as working.
fn pending(_: &AppState, _: &mut Cx<AppState>, surface: Surface, issue: &str) -> El {
    let p = palette();
    col()
        .key("screen")
        .role("region")
        .label(surface.label())
        .w_full()
        .h_full()
        .center()
        .gap(8.0)
        .child(
            text(surface.label())
                .key("screen/title")
                .font(HEADING)
                .color(p.ink),
        )
        .child(
            text(format!("Native {} arrives with {issue}.", surface.label()))
                .key("screen/pending")
                .font(type_::BODY)
                .color(p.soft),
        )
}

fn on_key(s: &mut AppState, key: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(event) = key_event(s, key, tx.focused()) else {
        return false;
    };
    let from_switch = tx.focused().and_then(Surface::from_nav_key).is_some();
    dispatch(s, event);
    if from_switch {
        tx.focus(s.surface.nav_key(), true);
    }
    true
}

pub fn spec() -> AppSpec<AppState> {
    AppSpec {
        min_size: Some(MIN_SIZE),
        on_key: Some(on_key),
        scenes: &[
            ("today", |s| s.surface = Surface::Today),
            ("scene", |s| s.surface = Surface::Scene),
            ("history", |s| s.surface = Surface::History),
            ("water", |s| s.surface = Surface::Water),
        ],
        ..AppSpec::new(TITLE, SIZE, AppState::default, view)
    }
}
