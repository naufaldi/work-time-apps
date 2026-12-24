//! The bar's update chip and its panel, and the Account panel's version line.

use rune::{El, Family, LiveRegion, TextDecoration, TextStyle, Tx, col, el, row, text};
use rune_headless::{self as hl, Acts, Placement, Popover};
use wt_ui::tokens::{radius, rgb, shadow};
use wt_ui::typography as ty;
use wt_ui::{Button, Ui};

use super::copy;
use super::live::{Stage, View};
use super::{
    Host, UpdatesState, cancel, check, close_panel, download, later, open_page, restart, show,
    toggle_panel,
};
use work_time_update::installed::Edition;

const PANEL_KEY: &str = "updates/panel";
const WARN_FILL: u32 = 0xFDE6DF;
const WARN_INK: u32 = 0x8A2A17;

fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight)
        .family(Family::Named(ty::UI_FAMILY))
        .lh(size * 1.4)
}

fn trigger<S: Host>(ui: &Ui, view: &View) -> El {
    let c = &ui.c;
    let face = row()
        .key("updates/trigger")
        .h(ui.target(34.0))
        .pl(11.0)
        .pr(13.0)
        .gap(7.0)
        .center()
        .radius(radius::ROUND)
        .fill(c.surface)
        .border(1.5, c.line2)
        .box_shadow(shadow::lip(0.1))
        .child(el().size(8.0, 8.0).radius(4.0).fill(c.marker).a11y_hidden())
        .child(
            text(copy::CHIP)
                .font(ty::BUTTON_SMALL)
                .color(c.ink)
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(toggle_panel::<S>);
    hl::Button::new(ui.paper_button(face))
        .label(copy::chip_name(view))
        .with_acts(acts)
        .build()
}

/// Whether the bar has the chip: a version waits for an answer, or its panel is open.
pub fn shown(state: &UpdatesState) -> bool {
    state.open
        || state.view.edition == Edition::StandIn
        || (state.view.stage.version().is_some() && !state.view.later)
}

/// The chip, only while a newer version wants an answer, and its panel in `layer`.
pub fn chip<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> Option<El> {
    let state = s.updates();
    let view = &state.view;
    if !shown(state) {
        return None;
    }
    Some(
        Popover::new(PANEL_KEY)
            .trigger(trigger::<S>(ui, view))
            .open(state.open)
            .placement(Placement::BottomEnd)
            .gap(8.0)
            .label(copy::title(view))
            .on_close_tx(close_panel::<S>)
            .content_with(|| panel::<S>(ui, view, s.resting()))
            .build(layer),
    )
}

fn panel<S: Host>(ui: &Ui, view: &View, resting: bool) -> El {
    let c = &ui.c;
    let failed = view.edition == Edition::StandIn || matches!(view.stage, Stage::Failed { .. });
    let title = copy::title(view);
    let mut p = wt_ui::panel(ui)
        .gap(12.0)
        .child(
            text(title.clone())
                .key("updates/title")
                .role("heading")
                .font(
                    TextStyle::new(19.0, 700.0)
                        .family(Family::Named(ty::HEADLINE_FAMILY))
                        .tracking(-0.015 * 19.0),
                )
                .color(c.ink)
                .wrap_anywhere()
                .w_full(),
        )
        .child(if failed {
            callout("updates/problem", copy::body(view))
        } else {
            text(copy::body(view))
                .key("updates/body")
                .font(font(13.5, 500.0))
                .color(c.soft)
                .wrap()
                .w_full()
        });
    if let Stage::Downloading { release, done } = &view.stage {
        p = p.child(bar(ui, &title, *done as f32 / release.size as f32));
    }
    if matches!(view.stage, Stage::Ready(_)) && !resting {
        p = p.child(
            text(copy::BUSY)
                .key("updates/busy")
                .role("status")
                .live_region(LiveRegion::Polite)
                .font(font(13.5, 600.0))
                .color(c.ink)
                .wrap()
                .w_full(),
        );
    }
    p.child(actions::<S>(ui, view, resting))
}

fn callout(key: &str, words: String) -> El {
    el().key(key.to_owned())
        .w_full()
        .py(9.0)
        .px(11.0)
        .radius(10.0)
        .fill(rgb(WARN_FILL))
        .role("alert")
        .live_region(LiveRegion::Assertive)
        .label(words.clone())
        .child(
            text(words)
                .font(font(13.5, 600.0))
                .color(rgb(WARN_INK))
                .wrap()
                .w_full()
                .a11y_hidden(),
        )
}

fn bar(ui: &Ui, name: &str, part: f32) -> El {
    let part = part.clamp(0.0, 1.0);
    row()
        .key("updates/progress")
        .role("status")
        .label(format!("{name}, {:.0}%", part * 100.0))
        .w_full()
        .h(8.0)
        .radius(4.0)
        .fill(ui.c.quiet)
        .child(
            el().key("updates/progress/done")
                .h(8.0)
                .grow(part)
                .radius(4.0)
                .fill(ui.c.ink)
                .a11y_hidden(),
        )
        .child(el().grow(1.0 - part))
}

type Act<S> = fn(&mut S, &mut Tx);

fn actions<S: Host>(ui: &Ui, view: &View, resting: bool) -> El {
    let button = |key: &str, words: &str, act: Act<S>| {
        Button::new(format!("updates/{key}"), words)
            .compact()
            .on_press_tx(act)
    };
    let later = button("later", copy::LATER, later::<S>).quiet();
    let mut out = row().w_full().gap(8.0).center_y().justify_end().flex_wrap();
    let news = || {
        link(
            ui,
            "updates/whats-new",
            copy::WHATS_NEW.into(),
            open_page::<S>,
        )
    };
    let pair = match &view.stage {
        _ if view.edition == Edition::StandIn => {
            return out.child(button("page", copy::PAGE, open_page::<S>).build(ui));
        }
        Stage::Offered(release) if view.can_install(release) => {
            out = out.child(news()).child(el().grow(1.0));
            [later, button("download", copy::DOWNLOAD, download::<S>)]
        }
        Stage::Offered(_) => [later, button("page", copy::PAGE, open_page::<S>)],
        Stage::Downloading { .. } => {
            return out.child(
                button("cancel", copy::CANCEL, cancel::<S>)
                    .quiet()
                    .build(ui),
            );
        }
        Stage::Ready(_) => [
            later,
            button("restart", copy::RESTART, restart::<S>).disabled(!resting),
        ],
        Stage::Failed { .. } => [later, button("again", copy::TRY_AGAIN, download::<S>)],
        Stage::Unchecked => {
            return out.child(button("again", copy::TRY_AGAIN, check::<S>).build(ui));
        }
        Stage::Quiet | Stage::Checking | Stage::Newest => return out,
    };
    out.children(pair.map(|b| b.build(ui)))
}

fn link<S: Host>(ui: &Ui, key: &str, words: String, act: Act<S>) -> El {
    let face = col()
        .key(key.to_owned())
        .min_h(ui.target(28.0))
        .py(4.0)
        .justify_center()
        .child(
            text(words.clone())
                .font(font(13.0, 600.0))
                .color(ui.c.link)
                .text_decoration(TextDecoration::underline(0..words.len()))
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(act);
    hl::Button::new(face).label(words).with_acts(acts).build()
}

/// The Account panel's last lines: this copy's version, and the way to look for a newer one.
pub fn about<S: Host>(s: &S, ui: &Ui) -> Option<El> {
    let view = &s.updates().view;
    let (line, action) = copy::about(view)?;
    let act: Act<S> = match (&view.edition, view.stage.version()) {
        (Edition::Portable, _) => open_page::<S>,
        (Edition::StandIn, _) | (_, Some(_)) => show::<S>,
        _ => check::<S>,
    };
    Some(
        row()
            .key("updates/about")
            .w_full()
            .mt(4.0)
            .pt(10.0)
            .gap(10.0)
            .center_y()
            .flex_wrap()
            .border_sides([1.0, 0.0, 0.0, 0.0], ui.c.line)
            .child(
                text(line)
                    .key("updates/version")
                    .role("status")
                    .live_region(LiveRegion::Polite)
                    .font(font(13.5, 500.0))
                    .color(ui.c.soft)
                    .wrap_anywhere()
                    .min_w(0.0)
                    .grow(1.0)
                    .shrink(),
            )
            .children(action.map(|words| link(ui, "updates/check", words, act))),
    )
}
