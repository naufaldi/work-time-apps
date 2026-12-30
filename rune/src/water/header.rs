//! The header's split control (one click logs the usual serving; the arrow opens Water) and the
//! quiet "Water?" card raised at a break or by a timed reminder. Both read only the snapshot.

use rune::{Color, El, TextStyle, Tx, col, el, icon, row, text};
use rune_headless::Acts;
use wt_ui::tokens::{motion as tm, radius, rgb, shadow};
use wt_ui::typography as ty;
use wt_ui::{Button, Ui, icons};

use super::copy::{format_ml, water_chip, water_summary};
use super::{Host, Purpose, WaterAction, log, request, usual};

/// `--water`, `--water-a`, `--water-tint` and the filled count's green.
pub(super) const WATER: u32 = 0x23806F;
pub(super) const WATER_A: u32 = 0x3FAE9B;
pub(super) const WATER_TINT: u32 = 0xDFF3EE;
const FILLED: u32 = 0x176454;

/// \`style\` at another size.
pub(super) const fn sz(style: TextStyle, size: f32) -> TextStyle {
    let mut t = style;
    t.size = size;
    t
}

/// \`style\` at another weight.
pub(super) const fn wt(style: TextStyle, weight: f32) -> TextStyle {
    let mut t = style;
    t.weight = weight;
    t
}

/// A pressable face with a name; `busy` keeps it focusable but inert (`aria-disabled`).
pub(super) fn pressable<S: 'static>(
    face: El,
    label: impl Into<String>,
    busy: bool,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let mut acts = Acts::default();
    acts.press_tx(on_press);
    rune_headless::Button::new(face)
        .label(label.into())
        .aria_disabled(busy)
        .with_acts(acts)
        .build()
}

/// The water drop on its tinted disc.
pub(super) fn drop(size: f32) -> El {
    el().size(size, size)
        .radius(size / 2.0)
        .fill(rgb(WATER_TINT))
        .center()
        .a11y_hidden()
        .child(icon(&icons::DROP, size * 0.55).color(rgb(WATER)))
}

/// The header's water control (`.water-split`): Log the usual serving, or open the Water tab.
/// The root puts it in the window bar on every surface, before the account menu.
pub fn header<S: Host>(s: &S, ui: &Ui) -> El {
    let c = &ui.c;
    let w = &s.snapshot().water;
    let busy = s.water().busy(&Purpose::Log);
    let usual_text = usual(w).map_or_else(
        || "a drink".to_string(),
        |u| format!("{}, {}", u.name, format_ml(u.ml as f64)),
    );
    let filled = w.drinks_today > 0;
    let face = row()
        .key("water/header/log")
        .h_full()
        .pl(9.0)
        .pr(7.0)
        .gap(6.0)
        .items_center()
        .corners([999.0, 0.0, 0.0, 999.0])
        .opacity(if busy { 0.6 } else { 1.0 })
        .help(format!("Log {usual_text}"))
        .child(drop(20.0))
        .child(
            text(water_chip(w))
                .key("water/header/count")
                .font(sz(ty::CLOCK_BAR, 13.5))
                .color(if filled { rgb(FILLED) } else { c.ink })
                .w(68.0)
                .truncate()
                .a11y_hidden(),
        );
    let log_button = pressable(
        if busy { face } else { ui.paper_button(face) },
        format!("Log {usual_text}. {}", water_summary(w)),
        busy,
        |s: &mut S, _| log(s, None, None),
    );
    let open_face = row()
        .key("water/header/open")
        .w(30.0)
        .h_full()
        .center()
        .border_sides([0.0, 0.0, 0.0, 1.0], c.line)
        .corners([0.0, 999.0, 999.0, 0.0])
        .fill(if s.water_shown() {
            rgb(0x78643C).alpha(0.08)
        } else {
            Color::TRANSPARENT
        })
        .help("Water tab")
        .child(
            icon(&icons::CHEVRON_RIGHT, 14.0)
                .color(if s.water_shown() { c.ink } else { c.soft })
                .a11y_hidden(),
        );
    let open = pressable(
        ui.paper_button(open_face),
        "Open the Water tab",
        false,
        |s: &mut S, _| s.open_water(),
    );
    row()
        .key("water/header")
        .role("group")
        .label("Water")
        .h(34.0)
        .radius(radius::ROUND)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lip(0.1))
        .child(log_button)
        .child(open)
}

/// The quiet "Water?" card (`.water-nudge`), top right under the bar, while one is open. It
/// never takes focus and never touches the timer. `bar` is how much of the layer the bar covers.
/// [`super::overlay`] adds it to the layer.
pub fn nudge<S: Host>(s: &S, ui: &Ui, bar: f32) -> Option<El> {
    let c = &ui.c;
    let w = &s.snapshot().water;
    let n = w.nudge.as_ref()?;
    let busy = s.water().busy(&Purpose::Answer);
    let drank_label = usual(w).map_or_else(
        || "Drank".to_string(),
        |u| format!("Drank {}, {}", u.name, format_ml(u.ml as f64)),
    );
    let answer = |kind| {
        let id = n.id.clone();
        move |s: &mut S| {
            if s.water().busy(&Purpose::Answer) {
                return;
            }
            request(
                s,
                WaterAction::Answer {
                    nudge_id: id.clone(),
                    kind,
                },
                Purpose::Answer,
            );
        }
    };
    let skip = Button::new("water/nudge/skip", "Skip")
        .quiet()
        .compact()
        .disabled(busy)
        .on_press(answer(work_time_core::water::WaterKind::Skip))
        .build(ui);
    let drank_face = row()
        .key("water/nudge/drank")
        .h(ui.target(36.0))
        .px(14.0)
        .radius(radius::BUTTON)
        .fill(c.ink)
        .box_shadow(shadow::top_light(0.18))
        .press_offset(0.0, 2.0)
        .press_motion(tm::PRESS, tm::PRESS)
        .opacity(if busy { 0.45 } else { 1.0 })
        .center()
        .child(
            text("Drank")
                .font(ty::BUTTON_SMALL)
                .color(Color::WHITE)
                .a11y_hidden(),
        );
    let on_drank = answer(work_time_core::water::WaterKind::Drank);
    let drank = pressable(drank_face, drank_label, busy, move |s: &mut S, _| {
        on_drank(s)
    });
    let width = (ui.width - 36.0).clamp(0.0, 300.0);
    let card = col()
        .key(format!("water/nudge/{}", n.id))
        .role("region")
        .label("Water?")
        .live_region(rune::LiveRegion::Polite)
        .w(width)
        .pt(14.0)
        .px(14.0)
        .pb(12.0)
        .gap(4.0)
        .radius(18.0)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lift(12.0, 28.0, 0.16))
        .transition(rune::Transition::offset(0.0, -6.0).combined(rune::Transition::opacity()))
        .transition_motion(tm::SURFACE, tm::SURFACE)
        .child(
            row().gap(12.0).child(drop(36.0)).child(
                col()
                    .shrink()
                    .gap(2.0)
                    .child(
                        text("Water?")
                            .font(sz(ty::DIALOG_TITLE, 18.0))
                            .role("heading"),
                    )
                    .child(
                        text(if n.timed {
                            "A drink now, if you feel like it."
                        } else {
                            "A drink at this break, if you feel like it."
                        })
                        .font(sz(ty::BODY, 13.5))
                        .color(c.soft)
                        .wrap(),
                    ),
            ),
        )
        .child(
            row()
                .mt(8.0)
                .gap(8.0)
                .justify_end()
                .child(skip)
                .child(drank),
        );
    Some(
        col()
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .items_end()
            .pt(bar + 12.0)
            .pr(18.0)
            .child(card),
    )
}
