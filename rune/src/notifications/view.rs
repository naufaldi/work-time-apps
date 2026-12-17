//! The header bell and its panel (main's \`Notifications.tsx\`: \`.mini-open.notify-open\`,
//! \`.notify-dot\`, \`.panel\`, \`.panel-msg\`/\`.panel-warn\`, \`.notify-list\` in \`src/styles.css\`).

use rune::{El, Family, LiveRegion, TextStyle, col, el, icon, row, text};
use rune_headless::{self as hl, Acts, Placement, Popover};
use wt_ui::tokens::{radius, rgb, shadow};
use wt_ui::typography as ty;
use wt_ui::{Button, Switch, Ui};

use super::copy::{self, Tone};
use super::live::Panel;
use super::{Host, act, close_panel, flip, toggle_panel};

const PANEL_KEY: &str = "notify/panel";
/// \`.panel-warn\`: \`#fde6df\` paper, \`#8a2a17\` ink.
const WARN_FILL: u32 = 0xFDE6DF;
const WARN_INK: u32 = 0x8A2A17;

fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(Family::Named(ty::UI_FAMILY))
}

fn trigger<S: Host>(ui: &Ui, blocked: bool) -> El {
    let c = &ui.c;
    let side = ui.target(34.0);
    let mut face = row()
        .key("notify/trigger")
        .size(side, side)
        .radius(radius::ROUND)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lip(0.1))
        .hover_fill(c.paper)
        .center()
        .help(if blocked {
            copy::TRIGGER_BLOCKED
        } else {
            copy::TRIGGER
        })
        .child(icon(&wt_ui::icons::BELL, 16.0).color(c.ink).a11y_hidden());
    if blocked {
        face = face.child(
            el().key("notify/dot")
                .size(8.0, 8.0)
                .radius(4.0)
                .fill(c.pip)
                .border(2.0, c.surface)
                .absolute(side - 14.0, 6.0)
                .a11y_hidden(),
        );
    }
    let mut acts = Acts::default();
    acts.press_tx(toggle_panel::<S>);
    hl::Button::new(face)
        .label(if blocked {
            copy::TRIGGER_BLOCKED
        } else {
            copy::TRIGGER
        })
        .with_acts(acts)
        .build()
}

fn message(ui: &Ui, key: &str, words: String, warn: bool) -> El {
    el().key(key.to_owned())
        .w_full()
        .py(9.0)
        .px(11.0)
        .radius(10.0)
        .fill(if warn {
            rgb(WARN_FILL)
        } else {
            ui.c.marker_tint
        })
        .role("status")
        .live_region(LiveRegion::Polite)
        .label(words.clone())
        .child(
            text(words)
                .font(font(13.5, 600.0).lh(13.5 * 1.4))
                .color(if warn { rgb(WARN_INK) } else { ui.c.ink })
                .wrap()
                .w_full()
                .a11y_hidden(),
        )
}

fn body<S: Host>(ui: &Ui, panel: Option<&Panel>) -> El {
    let c = &ui.c;
    let mut p = wt_ui::panel(ui)
        .gap(0.0)
        .child(
            text(copy::TITLE)
                .key("notify/panel-title")
                .role("heading")
                .font(
                    TextStyle::new(19.0, 700.0)
                        .family(Family::Named(ty::HEADLINE_FAMILY))
                        .tracking(-0.015 * 19.0),
                )
                .color(c.ink)
                .pb(4.0),
        )
        .child(
            text(copy::DESCRIPTION)
                .key("notify/panel-description")
                .font(font(13.5, 500.0).lh(13.5 * 1.4))
                .color(c.soft)
                .wrap()
                .w_full()
                .pb(12.0),
        );
    let Some(panel) = panel else {
        return p;
    };
    let status = copy::status(&panel.view);
    p = p
        .child(
            el().w_full().pb(8.0).child(
                Switch::new("notify/switch", copy::SWITCH, panel.view.enabled)
                    .disabled(panel.busy)
                    .on_toggle_tx(flip::<S>)
                    .build(ui),
            ),
        )
        .child(el().w_full().pb(12.0).child(message(
            ui,
            "notify/status",
            status.line.clone(),
            status.tone == Tone::Warn,
        )));
    if !status.actions.is_empty() {
        let mut acts = row().w_full().gap(8.0).justify_end().flex_wrap().pb(14.0);
        for (i, a) in status.actions.iter().copied().enumerate() {
            let b = Button::new(a.key(), a.label())
                .disabled(panel.busy)
                .on_press(move |s: &mut S| act(s, a));
            acts = acts.child(if i == 0 { b } else { b.quiet() }.build(ui));
        }
        p = p.child(acts);
    }
    if let Some(n) = &panel.notice {
        p = p.child(el().w_full().pb(12.0).child(message(
            ui,
            "notify/notice",
            n.words.clone(),
            n.warn,
        )));
    }
    let mut list = col()
        .key("notify/list")
        .role("list")
        .label(copy::LIST_LABEL)
        .w_full()
        .pt(12.0)
        .gap(4.0);
    for (i, item) in copy::SENT.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("notify/list/{i}"))
                .role("listitem")
                .label(*item)
                .w_full()
                .gap(8.0)
                .child(
                    text("•")
                        .font(font(13.5, 500.0))
                        .color(c.soft)
                        .a11y_hidden(),
                )
                .child(
                    text(*item)
                        .font(font(13.5, 500.0).lh(13.5 * 1.4))
                        .color(c.soft)
                        .wrap()
                        .shrink()
                        .a11y_hidden(),
                ),
        );
    }
    p.child(el().w_full().h(1.0).fill(c.line)).child(list)
}

/// The bell for the header bar, beside "Mini window" (main's order). The open panel goes on
/// \`layer\`. A red dot and the name "Notifications: blocked" show while the system blocks
/// alerts or hasn't been asked.
pub fn bell<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> El {
    let state = s.notifications();
    let panel = state.panel();
    let blocked = panel.is_some_and(|p| copy::status(&p.view).tone == Tone::Warn);
    Popover::new(PANEL_KEY)
        .trigger(trigger::<S>(ui, blocked))
        .open(state.is_open())
        .placement(Placement::BottomEnd)
        .gap(8.0)
        .label(copy::TITLE)
        .description(copy::DESCRIPTION)
        .on_close_tx(close_panel::<S>)
        .content_with(|| body::<S>(ui, panel))
        .build(layer)
}
