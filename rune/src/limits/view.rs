//! AI limits on Today: the strip or its quiet control, and the panel, in the Scene & Ledger look.

use rune::{Color, El, Family, LiveRegion, ScrollSpec, TextStyle, col, row, text};
use rune_headless::{self as hl, Acts, Placement, Popover};
use work_time_quota::Tool;
use wt_ui::tokens::{radius, rgb, rgba};
use wt_ui::typography as ty;
use wt_ui::{Button, Switch, Ui};

use super::copy::{self, Line, Tone, ToolView};
use super::{Host, LimitsState, check_now, close_panel, copy_setting, flip, toggle_panel};
use crate::today::Beside;

const PANEL_KEY: &str = "limits/panel";
const WARN_FILL: u32 = 0xFDE6DF;
const WARN_INK: u32 = 0x8A2A17;
const TRIGGER_HOVER: u32 = 0xE9E1CF;

fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).family(Family::Named(ty::UI_FAMILY))
}

fn slug(tool: Tool) -> &'static str {
    match tool {
        Tool::Codex => "codex",
        Tool::Claude => "claude",
        Tool::Agy => "agy",
    }
}

fn note(ui: &Ui, key: String, words: &str) -> El {
    text(words.to_owned())
        .key(key)
        .font(font(13.5, 500.0).lh(13.5 * 1.4))
        .color(ui.c.soft)
        .wrap()
        .w_full()
}

fn small_button<S: Host>(
    ui: &Ui,
    key: &str,
    words: &str,
    name: &str,
    quiet: bool,
    f: fn(&mut S, &mut rune::Tx),
) -> El {
    let face = row()
        .key(key.to_owned())
        .h(ui.target(30.0))
        .px(12.0)
        .radius(radius::ROUND)
        .fill(if quiet {
            Color::TRANSPARENT
        } else {
            ui.c.quiet
        })
        .hover_fill(rgb(TRIGGER_HOVER))
        .center()
        .child(
            text(words.to_owned())
                .font(font(13.0, 700.0))
                .color(if quiet { ui.c.soft } else { ui.c.ink })
                .a11y_hidden(),
        );
    let mut acts = Acts::default();
    acts.press_tx(f);
    hl::Button::new(face)
        .label(name.to_owned())
        .with_acts(acts)
        .build()
}

fn chip(ui: &Ui, t: &ToolView) -> El {
    let exhausted = t.tone == Tone::Exhausted;
    let ink = match t.tone {
        Tone::Exhausted => rgb(WARN_INK),
        Tone::Plain => ui.c.ink,
        Tone::Unknown => ui.c.soft,
    };
    let said = format!("{}: {}", t.tool.name(), t.chip);
    row()
        .key(format!("limits/chip/{}", slug(t.tool)))
        .role("listitem")
        .label(said)
        .min_h(28.0)
        .px(11.0)
        .gap(7.0)
        .center_y()
        .shrink()
        .radius(radius::ROUND)
        .fill(if exhausted {
            rgb(WARN_FILL)
        } else {
            ui.c.surface
        })
        .border(
            1.5,
            if exhausted {
                rgb(WARN_INK).alpha(0.3)
            } else {
                ui.c.line2
            },
        )
        .child(
            text(t.tool.name())
                .font(font(13.0, 700.0))
                .color(if exhausted { ink } else { ui.c.ink })
                .a11y_hidden(),
        )
        .child(
            text(t.chip.clone())
                .font(font(13.0, 550.0))
                .color(ink)
                .truncate()
                .help_when_truncated(t.chip.clone())
                .shrink()
                .a11y_hidden(),
        )
}

fn limit_row(ui: &Ui, key: String, l: &Line) -> El {
    let ink = match l.tone {
        Tone::Exhausted => rgb(WARN_INK),
        Tone::Plain => ui.c.ink,
        Tone::Unknown => ui.c.soft,
    };
    let group = l.group.as_deref().map(|g| format!("{g}, "));
    let said = format!(
        "{}{}: {}, {}",
        group.unwrap_or_default(),
        l.window,
        if l.tone == Tone::Unknown {
            "unknown"
        } else {
            &l.words
        },
        l.detail
    );
    col()
        .key(key)
        .role("listitem")
        .label(said)
        .w_full()
        .py(5.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(
                    text(l.window.clone())
                        .font(font(14.0, 600.0))
                        .color(ui.c.ink)
                        .truncate()
                        .shrink()
                        .grow(1.0)
                        .a11y_hidden(),
                )
                .child(
                    text(l.words.clone())
                        .font(font(14.0, 700.0))
                        .color(ink)
                        .a11y_hidden(),
                ),
        )
        .child(
            text(l.detail.clone())
                .font(font(13.0, 500.0).lh(13.0 * 1.4))
                .color(ui.c.soft)
                .wrap()
                .w_full()
                .a11y_hidden(),
        )
}

fn setup<S: Host>(ui: &Ui, state: &LimitsState) -> El {
    let setting = state.live.claude_setting();
    let mut acts = row().w_full().gap(10.0).center_y().justify_end();
    if let Some(done) = state.copied {
        acts = acts.child(
            text(if done {
                "Copied"
            } else {
                "Couldn\u{2019}t copy"
            })
            .key("limits/copied")
            .role("status")
            .live_region(LiveRegion::Polite)
            .font(font(13.0, 600.0))
            .color(ui.c.soft),
        );
    }
    col()
        .key("limits/claude/setup")
        .w_full()
        .gap(8.0)
        .child(note(
            ui,
            "limits/claude/setup-note".into(),
            copy::CLAUDE_SETUP,
        ))
        .child(
            row()
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(10.0)
                .fill(ui.c.quiet)
                .child(
                    text(setting)
                        .key("limits/claude/setting")
                        .font(font(12.5, 500.0).lh(12.5 * 1.4))
                        .color(ui.c.ink)
                        .wrap_anywhere()
                        .w_full(),
                ),
        )
        .child(
            acts.child(
                Button::new("limits/claude/copy", "Copy setting")
                    .quiet()
                    .compact()
                    .on_press_tx(copy_setting::<S>)
                    .build(ui),
            ),
        )
        .child(note(
            ui,
            "limits/claude/has-one".into(),
            copy::CLAUDE_HAS_ONE,
        ))
}

fn section<S: Host>(ui: &Ui, state: &LimitsState, t: &ToolView) -> El {
    let (tool, id) = (t.tool, slug(t.tool));
    let mut s = col()
        .key(format!("limits/{id}"))
        .role("group")
        .label(tool.name())
        .w_full()
        .gap(6.0)
        .child(
            Switch::new(format!("limits/{id}/switch"), tool.name(), t.on)
                .on_toggle(move |s: &mut S| flip(s, tool))
                .build(ui),
        );
    if !t.on {
        return s.child(note(
            ui,
            format!("limits/{id}/consent"),
            copy::consent(tool),
        ));
    }
    if let Some(reason) = &t.reason {
        s = s.child(note(ui, format!("limits/{id}/reason"), reason));
    }
    if t.needs_setup {
        s = s.child(setup::<S>(ui, state));
    }
    let mut list = col()
        .key(format!("limits/{id}/list"))
        .role("list")
        .label(format!("{} limits", tool.name()))
        .w_full();
    let mut group = None;
    for (i, l) in t.lines.iter().enumerate() {
        if l.group != group {
            group.clone_from(&l.group);
            if let Some(g) = &group {
                list = list.child(
                    text(g.clone())
                        .key(format!("limits/{id}/group/{i}"))
                        .font(font(12.5, 700.0))
                        .color(ui.c.soft)
                        .truncate()
                        .pt(6.0)
                        .a11y_hidden(),
                );
            }
        }
        list = list.child(limit_row(ui, format!("limits/{id}/limit/{i}"), l));
    }
    if !t.lines.is_empty() {
        s = s.child(list);
    }
    let as_of = if t.checking && !t.lines.is_empty() {
        Some("Checking\u{2026}")
    } else {
        t.as_of.as_deref()
    };
    if let Some(words) = as_of {
        s = s.child(note(ui, format!("limits/{id}/as-of"), words));
    }
    s
}

fn panel<S: Host>(ui: &Ui, state: &LimitsState) -> El {
    let c = &ui.c;
    let mut body = col()
        .key("limits/panel-body")
        .w_full()
        .px(18.0)
        .gap(12.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            text(copy::TITLE)
                .key("limits/panel-title")
                .role("heading")
                .font(
                    TextStyle::new(19.0, 700.0)
                        .family(Family::Named(ty::HEADLINE_FAMILY))
                        .tracking(-0.015 * 19.0),
                )
                .color(c.ink),
        )
        .child(note(
            ui,
            "limits/panel-description".into(),
            copy::DESCRIPTION,
        ));
    if let Some(e) = &state.error {
        body = body.child(
            text(e.clone())
                .key("limits/error")
                .role("alert")
                .font(font(13.5, 600.0).lh(13.5 * 1.4))
                .color(c.error)
                .wrap()
                .w_full(),
        );
    }
    for t in &state.tools {
        body = body
            .child(row().w_full().h(1.0).fill(c.line))
            .child(section::<S>(ui, state, t));
    }
    if state.tools.iter().any(|t| t.on) {
        body = body.child(
            row().w_full().justify_end().child(
                Button::new("limits/panel-check", "Check now")
                    .quiet()
                    .compact()
                    .disabled(state.tools.iter().any(|t| t.checking))
                    .on_press_tx(check_now::<S>)
                    .build(ui),
            ),
        );
    }
    wt_ui::panel(ui)
        .w((ui.width - 24.0).clamp(0.0, 400.0))
        .px(0.0)
        .max_h((ui.height - 72.0).max(160.0))
        .child(body)
}

/// AI limits beside Today's tools row: a quiet control while every tool is off, otherwise a
/// strip with one chip per tool. `None` until the first [`super::sync`].
pub fn beside<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> Option<Beside> {
    let state = s.limits();
    if state.tools.is_empty() {
        return None;
    }
    let words = if state.strip { "Details" } else { copy::TITLE };
    let quiet = !state.strip && !state.open;
    let details = Popover::new(PANEL_KEY)
        .trigger(small_button::<S>(
            ui,
            "limits/trigger",
            words,
            if state.strip {
                "AI limits details"
            } else {
                copy::TITLE
            },
            quiet,
            toggle_panel::<S>,
        ))
        .open(state.open)
        .placement(Placement::BottomEnd)
        .gap(8.0)
        .label(copy::TITLE)
        .description(copy::DESCRIPTION)
        .on_close_tx(close_panel::<S>)
        .content_with(|| panel::<S>(ui, state))
        .build(layer);
    if !state.strip {
        return Some(Beside::Trigger(details));
    }
    let checking = state.tools.iter().any(|t| t.checking);
    let mut chips = row()
        .key("limits/chips")
        .role("list")
        .label(copy::TITLE)
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .pt(4.0)
        .pb(2.0);
    for t in state.tools.iter().filter(|t| t.on) {
        chips = chips.child(chip(ui, t));
    }
    Some(Beside::Strip(
        col()
            .key("limits/strip")
            .role("region")
            .label(copy::TITLE)
            .w_full()
            .pt(10.0)
            .pr(12.0)
            .pb(10.0)
            .pl(16.0)
            .radius(16.0)
            .fill(rgba(0xFFFDF8, 0.72))
            .border(1.5, ui.c.line)
            .child(
                row()
                    .key("limits/head")
                    .w_full()
                    .min_h(32.0)
                    .gap(8.0)
                    .center_y()
                    .child(
                        text("AI LIMITS")
                            .key("limits/label")
                            .role("heading")
                            .label(copy::TITLE)
                            .font(ty::SECTION)
                            .color(ui.c.soft)
                            .grow(1.0),
                    )
                    .child(small_button::<S>(
                        ui,
                        "limits/check",
                        if checking {
                            "Checking\u{2026}"
                        } else {
                            "Check now"
                        },
                        if checking {
                            "Checking AI limits"
                        } else {
                            "Check AI limits now"
                        },
                        true,
                        check_now::<S>,
                    ))
                    .child(details),
            )
            .child(chips),
    ))
}
