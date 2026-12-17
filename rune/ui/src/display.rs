//! Read-only marks: effort pips and chips, category chips, the marker highlight, section labels.

use rune::{Color, El, Shadow, TextStyle, el, row, text};

use crate::tokens::{Mood, Sky, radius};
use crate::typography as ty;
use crate::ui::Ui;

/// Most dots `pips` draws; the effort chip beside them carries the exact count.
pub const MAX_PIPS: u32 = 12;

/// Effort as pips (`.pips`): `done` filled tomato dots, the rest of `planned` empty, at most
/// [`MAX_PIPS`]. Decorative, as in the current app: always pair them with [`effort_chip`], which
/// says "2 of 4 pomodoros done" to assistive technology.
pub fn pips(ui: &Ui, done: u32, planned: u32) -> El {
    let total = planned.max(done).min(MAX_PIPS);
    let mut r = row().gap(3.0).center_y();
    for i in 0..total {
        let on = i < done;
        let mut dot =
            el().size(9.0, 9.0)
                .radius(4.5)
                .fill(if on { ui.c.pip } else { ui.c.pip_empty });
        if on {
            dot = dot.box_shadow(Shadow {
                x: 0.0,
                y: -1.5,
                blur: 0.0,
                spread: 0.0,
                color: Color::BLACK.alpha(0.18),
                inset: true,
            });
        }
        r = r.child(dot);
    }
    r.a11y_hidden()
}

/// The effort chip `done / est 🍅` beside the pips.
pub fn effort_chip(ui: &Ui, done: u32, planned: u32) -> El {
    chip(ui, &format!("{done} / {planned} 🍅"), None)
        .label(format!("{done} of {planned} pomodoros done"))
}

/// What a chip's leading dot means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipDot {
    Focus,
    Break,
}

/// A small outlined paper chip (`.chip`), cut with "…" past 24 characters' width.
pub fn chip(ui: &Ui, label: &str, dot: Option<ChipDot>) -> El {
    let mut r = row()
        .h(24.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(radius::ROUND)
        .fill(ui.c.paper)
        .border(1.5, ui.c.line2)
        .w_fit()
        .max_w(13.0 * 0.55 * 24.0 + 20.0);
    if let Some(d) = dot {
        let color = match d {
            ChipDot::Focus => ui.c.pip,
            ChipDot::Break => Sky::of(Mood::Break).hill_a,
        };
        r = r.child(el().size(7.0, 7.0).radius(3.5).fill(color).a11y_hidden());
    }
    r.child(
        text(label.to_owned())
            .font(ty::CHIP)
            .color(ui.c.ink)
            .truncate()
            .help_when_truncated(label.to_owned()),
    )
}

/// Width of one digit cell, in ems. The bundled Fredoka subset has no `tnum` feature and its
/// digits differ in advance, so clocks set each digit in a cell wider than the widest digit.
pub const DIGIT_EM: f32 = 0.57;

/// A running clock such as "24:59" in `style`. Every digit sits in a fixed-width cell, so the
/// clock never shifts while it counts. Assistive technology reads the whole value once.
pub fn clock(value: &str, style: TextStyle, color: Color) -> El {
    let mut r = row().center_y().role("label").label(value.to_owned());
    for ch in value.chars() {
        let glyph = text(ch.to_string()).font(style).color(color).a11y_hidden();
        r = r.child(if ch.is_ascii_digit() {
            row().w(style.size * DIGIT_EM).justify_center().child(glyph)
        } else {
            glyph
        });
    }
    r
}

/// The marker highlight: only for the current subject (the active task, the remaining time).
/// `clock` sets it as a fixed-cell [`clock`] in Fredoka with the slight tilt of the sketch.
pub fn marker(ui: &Ui, words: &str, clock: bool) -> El {
    let style = if clock {
        ty::CLOCK_INLINE
    } else {
        ty::SENTENCE
    };
    let size = style.size;
    let mut m = row()
        .px(size * 0.2)
        .corners([0.32 * size, 0.5 * size, 0.4 * size, 0.55 * size])
        .fill(ui.c.marker)
        .child(if clock {
            self::clock(words, style, ui.c.ink)
        } else {
            text(words.to_owned()).font(style).color(ui.c.ink)
        });
    if clock {
        m = m.rotate(-1.0_f32.to_radians());
    }
    m
}

/// An upper-case section label (`.row-heading`), exposed as a heading.
pub fn section_label(ui: &Ui, label: &str) -> El {
    text(label.to_uppercase())
        .font(ty::SECTION)
        .color(ui.c.faint)
        .role("heading")
        .label(label.to_owned())
}

/// Ruled ledger paper (`.today` background): paper with a faint rule every 32pt, `height`
/// points tall. Put it behind Today's content; only Scene paints a sky.
pub fn ruled_paper(ui: &Ui, height: f32) -> El {
    let rule = crate::tokens::rgba(0x96825A, 0.07);
    let mut paper = el().w_full().h(height).fill(ui.c.paper).a11y_hidden();
    let mut y = 31.0;
    while y < height {
        paper = paper.child(el().absolute(0.0, y).w_full().h(1.0).fill(rule));
        y += 32.0;
    }
    paper
}

/// A Scene sky for `mood`: the full-bleed gradient only. Sun and hills belong to the Scene.
pub fn sky(mood: Mood) -> El {
    let s = Sky::of(mood);
    el().w_full()
        .h_full()
        .fill(s.bottom)
        .gradient(s.top, s.bottom)
        .motion(crate::tokens::motion::SURFACE)
}
