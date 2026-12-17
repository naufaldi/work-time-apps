//! The Water tab (`.water-view`): Glass + Rhythm. The left column is the summary glass, "How
//! much?" and today's drinks; the right one is the target, the reminder style and the folds.

use std::collections::HashMap;

use rune::{
    Color, El, GridTrack, LineCap, LiveRegion, ScrollSpec, Shape, Transition, Tx, col, el, icon,
    row, text, text_input,
};
use rune_headless::{Disclosure, RadioGroup, RadioItem, slider::Slider};
use work_time_core::water::{Serving, WaterView};
use wt_ui::tokens::{motion as tm, radius, rgb, rgba, shadow};
use wt_ui::typography as ty;
use wt_ui::{Choice, PickList, Switch, Ui, icons};

use super::copy::{
    self, ReminderMode, clock_to_minutes, drink_label, drink_time, format_ml, minutes_to_clock,
    settings_for_mode,
};
use super::header::{WATER, WATER_A, WATER_TINT, pressable, sz, wt};
use super::motion::{self as m, Goal};
use super::{
    AMOUNT_MAX, AMOUNT_MIN, AMOUNT_STEP, Host, Purpose, SERVINGS_MAX, WaterAction, WaterState, log,
    matching, mint_id, picked, remove, request, usual,
};

const HINT: u32 = 0xF1EBDD;
const SEG: u32 = 0xECE6D8;

/// The saved value behind every field Water lets a person type in, by field id.
pub(super) fn field_values(w: &WaterView) -> HashMap<String, String> {
    let mut out = HashMap::new();
    if let Some(t) = w.target {
        out.insert("target/drinks".into(), t.to_string());
    }
    if let Some(t) = w.target_ml {
        out.insert("target/ml".into(), t.to_string());
    }
    if let (Some(a), Some(b)) = (w.hours_from, w.hours_to) {
        out.insert("hours/from".into(), minutes_to_clock(a));
        out.insert("hours/to".into(), minutes_to_clock(b));
    }
    for s in &w.servings {
        out.insert(format!("serving/{}/name", s.id), s.name.clone());
        out.insert(format!("serving/{}/ml", s.id), s.ml.to_string());
    }
    out
}

/// A typed field's bounds: (min, max, step) for numbers.
fn bounds(field: &str) -> Option<(i64, i64, i64)> {
    match field {
        "target/drinks" => Some((1, 12, 1)),
        "target/ml" => Some((250, 10_000, 50)),
        f if f.ends_with("/ml") => Some((10, 3000, 10)),
        _ => None,
    }
}

fn revert<S: Host>(s: &mut S, field: &str) {
    if let Some(d) = s.water_mut().drafts.get_mut(field) {
        d.edit = rune::TextEdit::new(d.base.clone());
    }
}

fn with_serving(w: &WaterView, id: &str, f: impl FnOnce(&mut Serving)) -> Vec<Serving> {
    let mut list = w.servings.clone();
    if let Some(x) = list.iter_mut().find(|x| x.id == id) {
        f(x);
    }
    list
}

fn save_servings<S: Host>(s: &mut S, servings: Vec<Serving>, default_id: String, purpose: Purpose) {
    request(
        s,
        WaterAction::Servings {
            servings,
            default_id,
        },
        purpose,
    );
}

/// Saves a number field's value (already clamped) if it changed.
fn save_number<S: Host>(s: &mut S, field: &str, v: i64) {
    let w = s.snapshot().water.clone();
    if let Some(d) = s.water_mut().drafts.get_mut(field) {
        d.edit = rune::TextEdit::new(v.to_string());
    }
    match field {
        "target/drinks" if w.target != Some(v) => request(
            s,
            WaterAction::Target {
                drinks: Some(v),
                ml: None,
            },
            Purpose::Quiet,
        ),
        "target/ml" if w.target_ml != Some(v) => request(
            s,
            WaterAction::Target {
                drinks: None,
                ml: Some(v),
            },
            Purpose::Quiet,
        ),
        f if f.starts_with("serving/") => {
            let id = f
                .trim_start_matches("serving/")
                .trim_end_matches("/ml")
                .to_string();
            if w.servings.iter().any(|x| x.id == id && x.ml != v) {
                let list = with_serving(&w, &id, |x| x.ml = v);
                save_servings(s, list, w.default_serving_id.clone(), Purpose::Quiet);
            }
        }
        _ => {}
    }
}

/// Saves what a field holds, on Return or when focus leaves it. Blank or unreadable text goes
/// back to the saved value, as main's fields do; numbers are kept inside their range.
fn commit<S: Host>(s: &mut S, field: &str, tx: &mut Tx) {
    let Some(d) = s.water().draft(field) else {
        return;
    };
    let typed = d.edit.text.trim().to_string();
    if typed == d.base {
        return;
    }
    if let Some((min, max, _)) = bounds(field) {
        match typed.parse::<i64>() {
            Ok(v) => save_number(s, field, v.clamp(min, max)),
            Err(_) => revert(s, field),
        }
        return;
    }
    let w = s.snapshot().water.clone();
    if field == "hours/from" || field == "hours/to" {
        let (Some(from), Some(to)) = (w.hours_from, w.hours_to) else {
            return revert(s, field);
        };
        let Some(m) = clock_to_minutes(&typed) else {
            return revert(s, field);
        };
        let (f, t) = if field == "hours/from" {
            (m, to)
        } else {
            (from, m)
        };
        if f >= t {
            revert(s, field);
            return toast_now(s, copy::HOURS_ORDER, tx);
        }
        request(
            s,
            WaterAction::Hours {
                window: Some((f, t)),
            },
            Purpose::Quiet,
        );
        return;
    }
    if let Some(id) = field
        .strip_prefix("serving/")
        .and_then(|f| f.strip_suffix("/name"))
    {
        if typed.is_empty() {
            return revert(s, field);
        }
        let name: String = typed.chars().collect();
        let list = with_serving(&w, id, |x| x.name = name);
        save_servings(s, list, w.default_serving_id.clone(), Purpose::Quiet);
    }
}

fn set_amount<S: Host>(s: &mut S, amount: i64) {
    let a = amount.clamp(AMOUNT_MIN, AMOUNT_MAX);
    s.water_mut().amount = Some((a, None));
}

fn card(key: &str, ui: &Ui) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .min_w(0.0)
        .padding(18.0)
        .gap(12.0)
        .radius(18.0)
        .fill(ui.c.surface)
        .border(1.5, ui.c.line)
        .box_shadow(shadow::lip(0.06))
}

fn h2(words: &str) -> El {
    text(words.to_string())
        .font(
            sz(ty::DIALOG_TITLE, 18.0)
                .lh(18.0 * 1.2)
                .tracking(-0.015 * 18.0),
        )
        .role("heading")
}

fn hint(ui: &Ui, words: impl Into<String>) -> El {
    text(words.into())
        .font(sz(ty::BODY, 13.0).lh(13.0 * 1.45))
        .color(ui.c.soft)
        .wrap()
}

/// An underlined text action (`.link`).
fn link<S: 'static>(
    ui: &Ui,
    key: &str,
    words: &str,
    disabled: bool,
    f: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let face = el()
        .key(key.to_string())
        .py(4.0)
        .px(2.0)
        .opacity(if disabled { 0.5 } else { 1.0 })
        .child(
            col()
                .gap(1.0)
                .child(
                    text(words.to_string())
                        .font(ty::BUTTON_SMALL)
                        .color(ui.c.ink)
                        .a11y_hidden(),
                )
                .child(el().w_full().h(2.0).fill(rgb(WATER_A))),
        );
    let mut acts = rune_headless::Acts::default();
    acts.press_tx(f);
    rune_headless::Button::new(face)
        .label(words.to_string())
        .disabled(disabled)
        .with_acts(acts)
        .build()
}

/// A text field bound to a draft; Return or leaving it saves.
fn input<S: Host>(
    ui: &Ui,
    s: &S,
    field: &str,
    label: &str,
    width: f32,
    style: rune::TextStyle,
) -> El {
    let shown = s
        .water()
        .draft(field)
        .map(|d| d.edit.clone())
        .unwrap_or_else(|| {
            rune::TextEdit::new(
                field_values(&s.snapshot().water)
                    .remove(field)
                    .unwrap_or_default(),
            )
        });
    let f1 = field.to_string();
    let f2 = field.to_string();
    let f3 = field.to_string();
    let edit = text_input(&shown, style)
        .key(format!("water/field/{field}"))
        .label(label.to_string())
        .single_line()
        .no_focus_ring()
        .w_full()
        .min_w(0.0)
        .on_edit_opt(move |s: &mut S| s.water_mut().drafts.get_mut(&f1).map(|d| &mut d.edit))
        .on_submit(move |s: &mut S, tx| commit(s, &f2, tx))
        .on_focus_change(move |s: &mut S, focused, tx| {
            if !focused {
                commit(s, &f3, tx)
            }
        });
    row()
        .w(width)
        .h(38.0)
        .px(10.0)
        .items_center()
        .radius(10.0)
        .fill(ui.c.surface)
        .border(1.5, ui.c.line2)
        .focus_within_ring(2.0, 0.0, ui.c.ink)
        .child(edit)
}

/// `.num-field`: a number with − and + steppers and its unit.
fn number<S: Host>(
    ui: &Ui,
    s: &S,
    field: &str,
    label: &str,
    unit: &str,
    visible: bool,
    value: i64,
) -> El {
    let (min, max, step) = bounds(field).unwrap_or((0, i64::MAX, 1));
    let lower = label.to_lowercase();
    let stepper = |sign: i64, glyph: &str, name: String| {
        let f = field.to_string();
        let face = el()
            .key(format!(
                "water/field/{field}/{}",
                if sign < 0 { "less" } else { "more" }
            ))
            .w(30.0)
            .h_full()
            .center()
            .opacity(
                if (sign < 0 && value <= min) || (sign > 0 && value >= max) {
                    0.4
                } else {
                    1.0
                },
            )
            .child(
                text(glyph.to_string())
                    .font(sz(ty::CONTROL, 18.0))
                    .color(ui.c.soft)
                    .a11y_hidden(),
            );
        pressable(face, name, false, move |s: &mut S, _| {
            let current = s
                .water()
                .draft(&f)
                .and_then(|d| d.base.parse::<i64>().ok())
                .unwrap_or(value);
            let next = (current + sign * step).clamp(min, max);
            if next != current {
                save_number(s, &f, next);
            }
        })
    };
    let group = row()
        .h(38.0)
        .items_center()
        .radius(10.0)
        .fill(ui.c.surface)
        .border(1.5, ui.c.line2)
        .focus_within_ring(2.0, 0.0, ui.c.ink)
        .child(stepper(-1, "−", format!("Less {lower}")))
        .child(el().w(if visible { 64.0 } else { 52.0 }).child(bare_input(
            s,
            field,
            label,
            ty::CLOCK_SMALL,
        )))
        .child(stepper(1, "+", format!("More {lower}")));
    let mut out = row().min_h(44.0).gap(10.0).items_center();
    if visible {
        out = out.child(
            text(label.to_string())
                .font(sz(ty::SETTING, 15.0))
                .grow(1.0)
                .shrink()
                .a11y_hidden(),
        );
    }
    out.child(group).child(
        text(unit.to_string())
            .font(sz(ty::SMALL, 14.0))
            .color(ui.c.soft)
            .min_w(28.0)
            .a11y_hidden(),
    )
}

fn bare_input<S: Host>(s: &S, field: &str, label: &str, style: rune::TextStyle) -> El {
    let shown = s
        .water()
        .draft(field)
        .map(|d| d.edit.clone())
        .unwrap_or_else(|| {
            rune::TextEdit::new(
                field_values(&s.snapshot().water)
                    .remove(field)
                    .unwrap_or_default(),
            )
        });
    let f1 = field.to_string();
    let f2 = field.to_string();
    let f3 = field.to_string();
    text_input(&shown, style)
        .key(format!("water/field/{field}"))
        .label(label.to_string())
        .single_line()
        .no_focus_ring()
        .align(rune::Align::End)
        .w_full()
        .on_edit_opt(move |s: &mut S| s.water_mut().drafts.get_mut(&f1).map(|d| &mut d.edit))
        .on_submit(move |s: &mut S, tx| commit(s, &f2, tx))
        .on_focus_change(move |s: &mut S, focused, tx| {
            if !focused {
                commit(s, &f3, tx)
            }
        })
}

/// The glass (`.water-glass`): air, the liquid with its surface leaning while it moves, the
/// hatched band for drinks with no amount, the shine, and the amount target's dashed line.
fn glass(ui: &Ui, w: &WaterView, f: &m::Frame, tilt: f32, narrow: bool) -> El {
    let (gw, gh) = if narrow {
        (100.0_f32, 200.0_f32)
    } else {
        (150.0, 260.0)
    };
    let liquid_top = f.liquid_top as f32;
    let unknown_top = f.unknown_top as f32;
    let liquid = el()
        .key("water/glass/liquid")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .shape_with(move |[w, h], _| {
            let level = h - liquid_top * h;
            let a = tilt.clamp(-5.0, 5.0);
            let d = format!(
                "M0 {h} V{} C{} {} {} {} {w} {} V{h} Z",
                level + a,
                w * 0.35,
                level + a * 0.4,
                w * 0.65,
                level - a * 0.4,
                level - a
            );
            Shape::new().fill_svg(&d, rgb(WATER_A))
        });
    let band_h = unknown_top * gh;
    let band = el()
        .key("water/glass/unknown")
        .absolute(0.0, gh - band_h)
        .w_full()
        .h(band_h)
        .fill(rgb(0xB9E3DA))
        .clip_y()
        .shape_with(|[w, h], _| {
            let mut sh = Shape::new();
            let mut x = -h;
            while x < w + h {
                sh = sh.line(
                    [x, h],
                    [x + h, 0.0],
                    4.0,
                    LineCap::Butt,
                    rgba(0x3FAE9B, 0.55),
                );
                x += 11.3;
            }
            sh
        });
    let shine = el()
        .absolute(0.0, 0.0)
        .w_frac(0.3)
        .h_full()
        .linear_gradient(
            std::f32::consts::FRAC_PI_2,
            [
                (0.0, Color::WHITE.alpha(0.6)),
                (1.0, Color::WHITE.alpha(0.0)),
            ],
        )
        .a11y_hidden();
    let mut g = el()
        .key("water/glass")
        .role("img")
        .label(copy::glass_label(w))
        .w(gw)
        .h(gh)
        .self_end()
        .corners([12.0, 12.0, 20.0, 20.0])
        .clip_corners([12.0, 12.0, 20.0, 20.0])
        .fill(rgb(WATER_TINT))
        .border(2.5, rgba(0x23806F, 0.25))
        .child(liquid)
        .child(band)
        .child(shine);
    if let Some(t) = f.target_line {
        let y = gh - t as f32 * gh;
        g = g.child(
            el().key("water/glass/target")
                .absolute(0.0, y - 1.0)
                .w_full()
                .h(2.0)
                .shape_with(|[w, _], _| {
                    let mut sh = Shape::new();
                    let mut x = 0.0;
                    while x < w {
                        sh = sh.line(
                            [x, 1.0],
                            [(x + 6.0).min(w), 1.0],
                            2.0,
                            LineCap::Butt,
                            rgb(WATER),
                        );
                        x += 10.0;
                    }
                    sh
                })
                .a11y_hidden(),
        );
        g = g.child(
            el().absolute(gw - 6.0 - 70.0, (y - 22.0).max(2.0))
                .px(6.0)
                .py(1.0)
                .radius(radius::ROUND)
                .fill(ui.c.surface)
                .child(
                    text("Your target")
                        .font(wt(sz(ty::SMALL, 11.0), 700.0))
                        .color(rgb(WATER)),
                )
                .a11y_hidden(),
        );
    }
    if w.drinks_today == 0 {
        g = g.child(
            text("Empty")
                .key("water/glass/empty")
                .absolute(10.0, 10.0)
                .font(wt(sz(ty::SMALL, 11.0), 700.0))
                .color(rgb(WATER))
                .a11y_hidden(),
        );
    }
    g
}

/// Text drawn over a hidden copy of its widest form, so it never rewraps while it counts.
fn steady(key: &str, ghost: String, shown: String, style: rune::TextStyle, color: Color) -> El {
    el().key(key.to_string())
        .w_full()
        .child(
            text(ghost)
                .font(style)
                .wrap()
                .w_full()
                .opacity(0.0)
                .a11y_hidden(),
        )
        .child(
            text(shown)
                .key(format!("{key}/text"))
                .font(style)
                .color(color)
                .wrap()
                .absolute(0.0, 0.0)
                .w_full()
                .a11y_hidden(),
        )
}

/// The Today summary (`WaterSummary`): one motion drives glass, amount, count and bar.
fn summary<S: Host>(s: &S, ui: &Ui, narrow: bool) -> El {
    let w = &s.snapshot().water;
    let goal = Goal::of(w);
    let motion = match s.water().motion {
        Some(mo) if !ui.reduced_motion => mo,
        _ => m::still(m::levels_of(w)),
    };
    let levels = m::shown(&motion);
    let f = m::frame(&levels, goal);
    let span = m::frame(&motion.to, goal).liquid_top - m::frame(&motion.from, goal).liquid_top;
    let gh = if narrow { 200.0 } else { 260.0 };
    let tilt = (motion.v * span * gh * 0.025) as f32;
    let mut words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .self_end()
        .child(
            text("TODAY")
                .font(ty::SECTION)
                .color(ui.c.soft)
                .mb(6.0)
                .a11y_hidden(),
        )
        .child(
            text(format!(
                "{}, {}",
                format_ml(w.ml_today as f64),
                copy::true_line(w)
            ))
            .key("water/summary/spoken")
            .size(1.0, 1.0)
            .opacity(0.0),
        )
        .child(
            text(f.amount.clone())
                .key("water/summary/amount")
                .font(
                    sz(ty::PILL, if narrow { 48.0 } else { 64.0 })
                        .lh(if narrow { 48.0 } else { 64.0 })
                        .tracking(-0.02 * 64.0),
                )
                .a11y_hidden(),
        )
        .child(
            steady(
                "water/summary/line",
                m::widest_line(w.drinks_today, goal),
                f.line.clone(),
                ty::LEAD,
                ui.c.soft,
            )
            .mt(8.0),
        );
    if w.unknown_today > 0 {
        words = words.child(
            text(copy::unknown_text(w.unknown_today))
                .key("water/summary/unknown")
                .font(sz(ty::BODY, 13.0))
                .color(ui.c.soft)
                .wrap()
                .mt(6.0),
        );
    }
    if let Some(bar) = f.bar {
        let pct = copy::progress_pct(w).unwrap_or(0);
        let frac = (bar / 100.0).clamp(0.0, 1.0) as f32;
        words = words.child(
            el().key("water/summary/bar")
                .role("progressbar")
                .label("Progress to your target")
                .range_value(pct as f64, 0.0, 100.0)
                .mt(14.0)
                .w_full()
                .h(10.0)
                .radius(6.0)
                .fill(rgb(WATER_TINT))
                .clip_rounded(6.0)
                .child(
                    el().key("water/summary/fill")
                        .w_frac(frac)
                        .h_full()
                        .radius(6.0)
                        .fill(rgb(WATER_A)),
                ),
        );
    }
    let mut c = card("water/summary", ui).padding(if narrow { 18.0 } else { 26.0 });
    c = c.child(
        row()
            .gap(if narrow { 16.0 } else { 24.0 })
            .child(glass(ui, w, &f, tilt, narrow))
            .child(words),
    );
    c
}

/// "How much?": the stepper, the slider, the presets, Log and the header hint.
fn amount<S: Host>(s: &S, ui: &Ui) -> El {
    let w = &s.snapshot().water;
    let (amount, _) = picked(w, s.water());
    let current = matching(w, s.water()).cloned();
    let busy = s.water().busy(&Purpose::Log);
    let step = |sign: i64, glyph: &str, name: &str, off: bool| {
        let face = el()
            .key(format!(
                "water/amount/{}",
                if sign < 0 { "less" } else { "more" }
            ))
            .size(ui.target(44.0), ui.target(44.0))
            .radius(22.0)
            .fill(rgb(HINT))
            .center()
            .opacity(if off { 0.5 } else { 1.0 })
            .child(
                text(glyph.to_string())
                    .font(wt(sz(ty::CONTROL, 22.0), 700.0))
                    .a11y_hidden(),
            );
        let mut acts = rune_headless::Acts::default();
        acts.press(move |s: &mut S| {
            let (a, _) = picked(&s.snapshot().water, s.water());
            set_amount(s, a + sign * AMOUNT_STEP);
        });
        rune_headless::Button::new(face)
            .label(name.to_string())
            .disabled(off)
            .with_acts(acts)
            .build()
    };
    let frac = ((amount - AMOUNT_MIN) as f32 / (AMOUNT_MAX - AMOUNT_MIN) as f32).clamp(0.0, 1.0);
    let track = el()
        .w_full()
        .h(28.0)
        .items_center()
        .grid_columns(&[
            GridTrack::new(0.0, frac * 2.0),
            GridTrack::fixed(22.0),
            GridTrack::new(0.0, (1.0 - frac) * 2.0),
        ])
        .child(
            el().grid_place(0, 3, 0, 1)
                .h(6.0)
                .mt(11.0)
                .radius(3.0)
                .fill(rgb(WATER_TINT)),
        )
        .child(
            el().grid_place(0, 1, 0, 1)
                .h(6.0)
                .mt(11.0)
                .radius(3.0)
                .fill(rgb(WATER_A)),
        )
        .child(
            el().grid_place(1, 1, 0, 1)
                .size(22.0, 22.0)
                .mt(3.0)
                .radius(11.0)
                .fill(ui.c.surface)
                .border(2.0, rgb(WATER))
                .box_shadow(shadow::lift(2.0, 4.0, 0.15)),
        );
    let slider = Slider::new(
        "water/amount/slider",
        amount.clamp(AMOUNT_MIN, AMOUNT_MAX) as f32,
    )
    .range(AMOUNT_MIN as f32..=AMOUNT_MAX as f32)
    .step(AMOUNT_STEP as f32)
    .keyboard_step(AMOUNT_STEP as f32)
    .knob_size(22.0)
    .label("Amount")
    .value_text(format_ml(amount as f64))
    .content(track)
    .on_change(|s: &mut S, v: f32, _| set_amount(s, v.round() as i64))
    .build();
    let mut presets = row().flex_wrap().gap(8.0).mt(2.0).mb(6.0);
    for sv in &w.servings {
        let on = current.as_ref().is_some_and(|c| c.id == sv.id);
        let (id, ml) = (sv.id.clone(), sv.ml);
        let face = row()
            .key(format!("water/preset/{}", sv.id))
            .h(ui.target(36.0))
            .px(12.0)
            .radius(radius::BUTTON)
            .fill(if on { rgb(WATER_TINT) } else { ui.c.quiet })
            .border(if on { 1.5 } else { 0.0 }, rgb(WATER))
            .center()
            .max_w_full()
            .child(
                text(sv.name.clone())
                    .font(sz(ty::BUTTON_SMALL, 13.5))
                    .truncate()
                    .max_w(140.0)
                    .a11y_hidden(),
            )
            .child(
                text(format!(" · {}", format_ml(sv.ml as f64)))
                    .font(wt(sz(ty::BUTTON_SMALL, 13.5), 500.0))
                    .a11y_hidden(),
            );
        presets = presets.child(pressable(
            face,
            format!("{} · {}", sv.name, format_ml(sv.ml as f64)),
            false,
            move |s: &mut S, _| s.water_mut().amount = Some((ml, Some(id.clone()))),
        ));
    }
    let log_face = row()
        .key("water/log")
        .h(58.0)
        .pl(8.0)
        .pr(24.0)
        .gap(12.0)
        .items_center()
        .radius(radius::ROUND)
        .fill(ui.c.pill)
        .box_shadow(shadow::top_light(0.18))
        .press_offset(0.0, 3.0)
        .press_motion(tm::PRESS, tm::PRESS)
        .opacity(if busy { 0.6 } else { 1.0 })
        .child(
            el().size(42.0, 42.0)
                .radius(21.0)
                .fill(ui.c.pill_dot)
                .center()
                .child(icon(&icons::DROP, 20.0).color(ui.c.ink).a11y_hidden()),
        )
        .child(
            text(format!("Log {}", format_ml(amount as f64)))
                .font(sz(ty::PILL, 20.0))
                .color(Color::WHITE)
                .a11y_hidden(),
        );
    let log_id = current.as_ref().map(|c| c.id.clone());
    let log_btn = el()
        .key("water/log-wrap")
        .child(
            el().absolute(0.0, 4.0)
                .w_full()
                .h(58.0)
                .radius(radius::ROUND)
                .fill(Color::BLACK)
                .a11y_hidden(),
        )
        .child(pressable(
            log_face,
            format!("Log {}", format_ml(amount as f64)),
            busy,
            move |s: &mut S, _| match &log_id {
                Some(id) => log(s, Some(id.clone()), None),
                None => log(s, None, Some(amount)),
            },
        ));
    let mut log_row = row().flex_wrap().gap(12.0).items_center().child(log_btn);
    if current.is_none() {
        log_row = log_row.child(link(
            ui,
            "water/save-serving",
            "Save as a serving",
            false,
            move |s: &mut S, tx| save_as_serving(s, amount, tx),
        ));
    }
    let usual_text = usual(w).map_or_else(
        || "a drink".to_string(),
        |u| format!("{} · {}", u.name, format_ml(u.ml as f64)),
    );
    let mut hint_row = row()
        .flex_wrap()
        .gap(4.0)
        .items_center()
        .mt(10.0)
        .child(
            text("Header drop logs ")
                .font(sz(ty::BODY, 13.0))
                .color(ui.c.soft),
        )
        .child(
            text(format!("{usual_text}."))
                .key("water/hint/usual")
                .font(wt(sz(ty::BODY, 13.0), 750.0))
                .color(ui.c.ink),
        );
    if current.as_ref().map(|c| &c.id) != Some(&w.default_serving_id) {
        hint_row = hint_row.child(link(
            ui,
            "water/use-amount",
            "Use this amount instead",
            false,
            move |s: &mut S, tx| pick_for_header(s, amount, tx),
        ));
    }
    card("water/amount", ui)
        .gap(0.0)
        .child(h2("How much?").mb(12.0))
        .child(
            row()
                .gap(10.0)
                .items_center()
                .mt(4.0)
                .mb(10.0)
                .child(step(-1, "−", "Less", amount <= AMOUNT_MIN))
                .child(
                    text(format_ml(amount as f64))
                        .key("water/amount/value")
                        .font(sz(ty::PILL, 40.0))
                        .min_w(150.0)
                        .align(rune::Align::Center)
                        .live_region(LiveRegion::Polite),
                )
                .child(step(1, "+", "More", amount >= AMOUNT_MAX)),
        )
        .child(slider)
        .child(presets.mt(12.0).mb(18.0))
        .child(log_row)
        .child(hint_row)
}

fn toast_now<S: Host>(s: &mut S, message: &str, tx: &mut Tx) {
    let clock = tx.clock();
    s.water_mut().show_toast(message.to_string(), None, clock);
    tx.wake_at_key(super::TOAST_WAKE, clock + super::TOAST_S);
}

fn save_as_serving<S: Host>(s: &mut S, amount: i64, tx: &mut Tx) {
    let w = s.snapshot().water.clone();
    if w.servings.len() >= SERVINGS_MAX {
        return toast_now(s, copy::SERVINGS_MAX_TOAST, tx);
    }
    let id = mint_id(s);
    let mut list = w.servings.clone();
    list.push(Serving {
        id,
        name: format!("{} serving", format_ml(amount as f64)),
        ml: amount,
    });
    save_servings(s, list, w.default_serving_id, Purpose::SavedServing);
}

fn pick_for_header<S: Host>(s: &mut S, amount: i64, tx: &mut Tx) {
    let w = s.snapshot().water.clone();
    if let Some(m) = matching(&w, s.water()).cloned() {
        return save_servings(s, w.servings.clone(), m.id, Purpose::HeaderServing(m.name));
    }
    if w.servings.len() >= SERVINGS_MAX {
        return toast_now(s, copy::SERVINGS_MAX_TOAST, tx);
    }
    let id = mint_id(s);
    let name = format!("{} serving", format_ml(amount as f64));
    let mut list = w.servings.clone();
    list.push(Serving {
        id: id.clone(),
        name: name.clone(),
        ml: amount,
    });
    save_servings(s, list, id, Purpose::HeaderServing(name));
}

/// Today's drinks (`WaterLog`), newest first. A removed row leaves with a fade while the rows
/// below close up; the toast's Undo brings it back.
fn drinks<S: Host>(s: &S, ui: &Ui) -> El {
    let w = &s.snapshot().water;
    let usual_text = usual(w).map_or_else(
        || "usual drink".to_string(),
        |u| format!("{} ({})", u.name.to_lowercase(), format_ml(u.ml as f64)),
    );
    let mut c = card("water/drinks", ui).gap(0.0).child(
        h2("Today")
            .key("water/drinks/heading")
            .focusable(true)
            .tab_index(-1)
            .mb(12.0),
    );
    if w.drinks.is_empty() {
        c = c.child(
            text(format!(
                "Nothing logged yet today. One click on the drop in the header logs your {usual_text}."
            ))
            .key("water/drinks/empty")
            .font(ty::BODY)
            .color(ui.c.soft)
            .wrap()
            .padding(16.0)
            .py(22.0)
            .radius(14.0)
            .border(1.5, ui.c.line2)
            .border_dash(5.0, 4.0)
            .transition(Transition::opacity()),
        );
        return c;
    }
    let ids: Vec<String> = w.drinks.iter().map(|d| d.id.clone()).collect();
    let mut list = col()
        .key("water/drinks/list")
        .role("list")
        .label("Drinks today")
        .motion(tm::SURFACE);
    let last = w.drinks.len() - 1;
    for (i, d) in w.drinks.iter().enumerate() {
        let label = drink_label(d.name.as_deref(), d.ml);
        let time = drink_time(d.at);
        let id = d.id.clone();
        let next_focus = ids
            .get(i + 1)
            .or(if i > 0 { ids.get(i - 1) } else { None })
            .cloned();
        let x = el()
            .key(format!("water/drink/{}/remove", d.id))
            .size(32.0, 32.0)
            .radius(16.0)
            .hover_fill(rgb(0x78643C).alpha(0.08))
            .center()
            .child(icon(&icons::CROSS, 14.0).color(ui.c.faint).a11y_hidden());
        let remove_btn = pressable(
            x,
            format!("Remove {label} at {time}"),
            false,
            move |s: &mut S, tx: &mut Tx| {
                if tx.focus_visible() {
                    match &next_focus {
                        Some(n) => tx.focus(format!("water/drink/{n}/remove"), true),
                        None => tx.focus("water/drinks/heading", true),
                    }
                }
                remove(s, id.clone());
            },
        );
        let amount = match d.ml {
            None => text("No amount").font(ty::SMALL).color(ui.c.faint),
            Some(ml) => text(format_ml(ml as f64))
                .font(sz(ty::CLOCK_SMALL, 15.0))
                .color(rgb(WATER)),
        };
        list = list.child(
            row()
                .key(format!("water/drink/{}", d.id))
                .role("listitem")
                .min_h(50.0)
                .py(4.0)
                .pl(6.0)
                .pr(4.0)
                .gap(12.0)
                .items_center()
                .border_sides(
                    [0.0, 0.0, if i == last { 0.0 } else { 1.0 }, 0.0],
                    ui.c.line,
                )
                .transition(Transition::offset(0.0, -8.0).combined(Transition::opacity()))
                .transition_motion(tm::SURFACE, tm::POP)
                .child(
                    text(time.clone())
                        .font(sz(ty::CLOCK_SMALL, 15.0))
                        .color(ui.c.soft)
                        .w(56.0),
                )
                .child(
                    text(label.clone())
                        .font(sz(ty::ROW_TITLE, 17.0))
                        .grow(1.0)
                        .shrink()
                        .truncate()
                        .help_when_truncated(label),
                )
                .child(amount)
                .child(remove_btn),
        );
    }
    c.child(list)
}

/// A pill radio (`OptionGroup`) for the target kind.
fn target<S: Host>(s: &S, ui: &Ui) -> El {
    let w = &s.snapshot().water;
    let kind = if w.target.is_some() {
        "drinks"
    } else if w.target_ml.is_some() {
        "ml"
    } else {
        "none"
    };
    let kinds = [
        ("none", "No target"),
        ("drinks", "Drinks"),
        ("ml", "Amount"),
    ];
    let items = kinds.iter().map(|(id, label)| {
        let on = *id == kind;
        RadioItem::new(*id, *label).checked(on).visual(
            el().key(format!("water/target/{id}"))
                .h(32.0)
                .px(14.0)
                .radius(radius::ROUND)
                .fill(if on { ui.c.surface } else { Color::TRANSPARENT })
                .box_shadow(if on {
                    shadow::lift(1.0, 3.0, 0.12)
                } else {
                    shadow::lift(0.0, 0.0, 0.0)
                })
                .center()
                .motion(tm::TOGGLE)
                .child(
                    text(*label)
                        .font(sz(ty::CONTROL, 13.5))
                        .color(if on { ui.c.ink } else { ui.c.soft })
                        .a11y_hidden(),
                ),
        )
    });
    let group = RadioGroup::new("water/target")
        .label("Personal target")
        .items(items)
        .container(
            row()
                .self_start()
                .gap(2.0)
                .padding(3.0)
                .radius(radius::ROUND)
                .fill(rgb(SEG)),
        )
        .on_select(|s: &mut S, _, id: &str| {
            let w = &s.snapshot().water;
            let (drinks, ml) = match id {
                "drinks" if w.target.is_none() => (Some(6), None),
                "ml" if w.target_ml.is_none() => (None, Some(2000)),
                "none" if w.target.is_some() || w.target_ml.is_some() => (None, None),
                _ => return,
            };
            request(s, WaterAction::Target { drinks, ml }, Purpose::Quiet);
        })
        .build();
    let mut c = card("water/target-card", ui)
        .gap(0.0)
        .child(h2("Target").mb(12.0))
        .child(group);
    if let Some(t) = w.target {
        c = c.child(number(ui, s, "target/drinks", "Drinks a day", "drinks", true, t).mt(12.0));
    }
    if let Some(t) = w.target_ml {
        c = c.child(number(ui, s, "target/ml", "Amount a day", "ml", true, t).mt(12.0));
    }
    c.child(
        hint(
            ui,
            if kind == "none" {
                copy::TARGET_HINT_NONE
            } else {
                copy::TARGET_HINT_SET
            },
        )
        .key("water/target/hint")
        .mt(10.0),
    )
}

/// A settings row (`.setting`): its label at the left, the control at the right.
fn setting(ui: &Ui, label: &str, control: El) -> El {
    row()
        .min_h(40.0)
        .gap(10.0)
        .items_center()
        .child(
            text(label.to_string())
                .font(ty::SETTING)
                .color(ui.c.ink)
                .grow(1.0)
                .shrink()
                .wrap()
                .a11y_hidden(),
        )
        .child(control)
}

fn save_reminders<S: Host>(s: &mut S, enabled: bool, interval_min: i64, timed_min: Option<i64>) {
    request(
        s,
        WaterAction::Reminders {
            enabled,
            interval_min,
            timed_min,
        },
        Purpose::Quiet,
    );
}

/// "How should it remind you?": four stationary modes; the settings under them keep one height
/// whichever mode is picked, so the next-reminder line never jumps.
fn reminders<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> El {
    let w = &s.snapshot().water;
    let now = s.now_ms();
    let mode = ReminderMode::of(w);
    let items = ReminderMode::ALL.iter().map(|m| {
        let on = *m == mode;
        RadioItem::new(m.id(), m.label())
            .description(m.description())
            .checked(on)
            .visual(
                col()
                    .key(format!("water/mode/{}", m.id()))
                    .min_h(76.0)
                    .py(12.0)
                    .px(14.0)
                    .gap(3.0)
                    .radius(14.0)
                    .fill(if on { rgb(WATER_TINT) } else { ui.c.paper })
                    .border(
                        if on { 2.0 } else { 1.5 },
                        if on { rgb(WATER) } else { ui.c.line },
                    )
                    .child(
                        text(m.label())
                            .font(wt(sz(ty::CONTROL, 15.0), 750.0))
                            .a11y_hidden(),
                    )
                    .child(
                        text(m.description())
                            .font(sz(ty::BODY, 13.0))
                            .color(ui.c.soft)
                            .wrap()
                            .a11y_hidden(),
                    ),
            )
    });
    let modes = RadioGroup::new("water/modes")
        .label("Reminder style")
        .items(items)
        .container(
            el().w_full()
                .grid_columns(&[GridTrack::new(0.0, 1.0), GridTrack::new(0.0, 1.0)])
                .gap(10.0),
        )
        .on_select(|s: &mut S, _, id: &str| {
            let w = s.snapshot().water.clone();
            let Some(mode) = ReminderMode::ALL.into_iter().find(|m| m.id() == id) else {
                return;
            };
            if mode == ReminderMode::of(&w) {
                return;
            }
            let (enabled, timed) = settings_for_mode(&w, mode);
            save_reminders(s, enabled, w.interval_min, timed);
        })
        .build();
    let hours_on = w.hours_from.is_some();
    let rows = if hours_on { 4.0 } else { 3.0 };
    let settings_h = rows * 40.0 + (rows - 1.0) * 2.0;
    let mut settings = col().key("water/settings").w_full().gap(2.0);
    if w.enabled {
        let mut pick = PickList::new(
            "water/interval",
            "At breaks, no more than every",
            |s: &mut S| &mut s.water_mut().interval_menu,
        )
        .current(Some(w.interval_min.to_string()));
        for (v, l) in copy::INTERVAL_CHOICES {
            pick = pick.choice(Choice::new(v.to_string(), l));
        }
        let control = pick.build(
            ui,
            &s.water().interval_menu,
            layer,
            |s: &mut S, id: &str, _| {
                let w = s.snapshot().water.clone();
                if let Ok(v) = id.parse::<i64>()
                    && v != w.interval_min
                {
                    save_reminders(s, w.enabled, v, w.timed_min);
                }
            },
        );
        let row =
            setting(ui, "At breaks, no more than every", control).key("water/setting/interval");
        settings = settings.child(if mode == ReminderMode::Breaks {
            row.min_h(82.0)
        } else {
            row
        });
    }
    if let Some(timed) = w.timed_min {
        let mut pick = PickList::new("water/timed", "On the clock, every", |s: &mut S| {
            &mut s.water_mut().timed_menu
        })
        .current(Some(timed.to_string()));
        for (v, l) in copy::TIMED_CHOICES {
            pick = pick.choice(Choice::new(v.to_string(), l));
        }
        let control = pick.build(
            ui,
            &s.water().timed_menu,
            layer,
            |s: &mut S, id: &str, _| {
                let w = s.snapshot().water.clone();
                if let Ok(v) = id.parse::<i64>()
                    && Some(v) != w.timed_min
                {
                    save_reminders(s, w.enabled, w.interval_min, Some(v));
                }
            },
        );
        let row = setting(ui, "On the clock, every", control).key("water/setting/timed");
        settings = settings.child(if mode == ReminderMode::Clock {
            row.min_h(82.0)
        } else {
            row
        });
    }
    if mode != ReminderMode::Off {
        settings = settings.child(
            row()
                .key("water/setting/hours")
                .min_h(40.0)
                .items_center()
                .child(
                    Switch::new("water/hours-switch", "Only in work hours", hours_on)
                        .on_toggle(|s: &mut S| {
                            let on = s.snapshot().water.hours_from.is_some();
                            let window = if on { None } else { Some((9 * 60, 18 * 60)) };
                            request(s, WaterAction::Hours { window }, Purpose::Quiet);
                        })
                        .build(ui)
                        .w_full(),
                ),
        );
        if hours_on {
            settings = settings.child(
                setting(
                    ui,
                    "Between",
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(input(ui, s, "hours/from", "From", 76.0, ty::INPUT))
                        .child(text("–").a11y_hidden())
                        .child(input(ui, s, "hours/to", "To", 76.0, ty::INPUT)),
                )
                .key("water/setting/between"),
            );
        }
    }
    let next = text(copy::rhythm_line(w, now))
        .key("water/next")
        .role("status")
        .font(ty::CONTROL)
        .color(ui.c.ink)
        .wrap()
        .min_h(40.0)
        .transition(Transition::opacity());
    let details = if mode == ReminderMode::Off {
        col()
            .key("water/details")
            .w_full()
            .h(settings_h + 52.0)
            .justify_center()
            .child(next)
    } else {
        col()
            .key("water/details")
            .w_full()
            .child(settings.min_h(settings_h))
            .child(next.mt(12.0))
    };
    card("water/reminders", ui)
        .gap(0.0)
        .child(h2("How should it remind you?").mb(12.0))
        .child(modes)
        .child(el().w_full().h(1.0).fill(ui.c.line).mt(12.0).mb(8.0))
        .child(details)
        .child(hint(ui, copy::RHYTHM_HINT).mt(10.0))
}

/// A folding card (`.water-fold`): the title row with + / – opens its body.
fn fold<S: Host>(
    ui: &Ui,
    key: &str,
    title: &str,
    open: bool,
    toggle: fn(&mut WaterState),
    body: El,
) -> El {
    let trigger = row()
        .w_full()
        .padding(18.0)
        .items_center()
        .child(
            text(title.to_string())
                .font(sz(ty::DIALOG_TITLE, 18.0))
                .grow(1.0)
                .a11y_hidden(),
        )
        .child(
            text(if open { "–" } else { "+" })
                .font(sz(ty::INPUT, 22.0))
                .color(ui.c.soft)
                .a11y_hidden(),
        );
    let (t, content) = Disclosure::new(key.to_string(), open)
        .label(title.to_string())
        .trigger(trigger)
        .content(body.px(18.0).pb(18.0))
        .on_toggle(move |s: &mut S| toggle(s.water_mut()))
        .build_parts();
    let mut c = col()
        .key(format!("{key}-card"))
        .w_full()
        .radius(18.0)
        .fill(ui.c.surface)
        .border(1.5, ui.c.line)
        .box_shadow(shadow::lip(0.06))
        .clip_rounded(18.0)
        .motion(tm::SURFACE)
        .child(t);
    if let Some(content) = content {
        c = c.child(content.transition(Transition::opacity()));
    }
    c
}

/// "Your servings": which one the header logs, names, amounts, delete and add.
fn servings<S: Host>(s: &S, ui: &Ui) -> El {
    let w = &s.snapshot().water;
    let mut list = col()
        .key("water/servings")
        .role("radiogroup")
        .label("The header drop logs")
        .w_full();
    let only = w.servings.len() < 2;
    for sv in &w.servings {
        let on = sv.id == w.default_serving_id;
        let id = sv.id.clone();
        let dot = el()
            .size(20.0, 20.0)
            .radius(10.0)
            .border(2.0, if on { rgb(WATER) } else { ui.c.line2 })
            .center()
            .child(el().size(10.0, 10.0).radius(5.0).fill(if on {
                rgb(WATER)
            } else {
                Color::TRANSPARENT
            }));
        let radio = RadioItem::new(sv.id.clone(), format!("Header drop logs {}", sv.name))
            .checked(on)
            .visual(
                el().key(format!("water/serving/{}/default", sv.id))
                    .size(32.0, 32.0)
                    .center()
                    .child(dot),
            )
            .on_select(move |s: &mut S| {
                let w = s.snapshot().water.clone();
                if w.default_serving_id != id {
                    save_servings(s, w.servings.clone(), id.clone(), Purpose::Quiet);
                }
            })
            .build();
        let del_id = sv.id.clone();
        let x = el()
            .key(format!("water/serving/{}/delete", sv.id))
            .size(32.0, 32.0)
            .radius(16.0)
            .hover_fill(rgb(0x78643C).alpha(0.08))
            .opacity(if only { 0.4 } else { 1.0 })
            .center()
            .child(icon(&icons::CROSS, 14.0).color(ui.c.faint).a11y_hidden());
        let mut acts = rune_headless::Acts::default();
        acts.press(move |s: &mut S| {
            let w = s.snapshot().water.clone();
            let list: Vec<Serving> = w
                .servings
                .iter()
                .filter(|x| x.id != del_id)
                .cloned()
                .collect();
            let Some(first) = list.first() else { return };
            let def = if w.default_serving_id == del_id {
                first.id.clone()
            } else {
                w.default_serving_id.clone()
            };
            save_servings(s, list, def, Purpose::Quiet);
        });
        let delete = rune_headless::Button::new(x)
            .label(format!("Delete serving {}", sv.name))
            .disabled(only)
            .with_acts(acts)
            .build();
        list = list.child(
            row()
                .key(format!("water/serving/{}", sv.id))
                .gap(8.0)
                .py(6.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], ui.c.line)
                .child(radio)
                .child(
                    el().grow(1.0).shrink().min_w(0.0).child(
                        input(
                            ui,
                            s,
                            &format!("serving/{}/name", sv.id),
                            &format!("Name of {}", sv.name),
                            0.0,
                            ty::INPUT,
                        )
                        .w_full(),
                    ),
                )
                .child(number(
                    ui,
                    s,
                    &format!("serving/{}/ml", sv.id),
                    &format!("Amount of {}", sv.name),
                    "ml",
                    false,
                    sv.ml,
                ))
                .child(delete),
        );
    }
    col()
        .w_full()
        .gap(6.0)
        .child(list)
        .child(row().child(link(
            ui,
            "water/servings/add",
            "+ Add a serving",
            w.servings.len() >= SERVINGS_MAX,
            |s: &mut S, _| {
                let w = s.snapshot().water.clone();
                if w.servings.len() >= SERVINGS_MAX {
                    return;
                }
                let id = mint_id(s);
                let mut list = w.servings.clone();
                list.push(Serving {
                    id,
                    name: "New serving".into(),
                    ml: 200,
                });
                save_servings(s, list, w.default_serving_id, Purpose::Quiet);
            },
        )))
        .child(hint(ui, copy::SERVINGS_HINT))
}

fn guide(ui: &Ui, avail: f32) -> El {
    let cols = (((avail + 12.0) / (200.0 + 12.0)).floor() as usize).clamp(1, 3);
    let mut terms = el()
        .w_full()
        .grid_columns(&vec![GridTrack::new(0.0, 1.0); cols])
        .gap(12.0);
    for (h, what, ps) in copy::GUIDE_TERMS {
        let mut t = col()
            .padding(14.0)
            .gap(4.0)
            .radius(14.0)
            .fill(ui.c.paper)
            .child(
                text(h)
                    .font(wt(sz(ty::CONTROL, 15.0), 750.0))
                    .role("heading"),
            )
            .child(
                text(what)
                    .font(sz(ty::BODY, 13.0))
                    .color(ui.c.soft)
                    .wrap()
                    .mb(4.0),
            );
        for p in ps {
            t = t.child(text(p).font(sz(ty::BODY, 14.0).lh(21.0)).wrap().mb(4.0));
        }
        terms = terms.child(t);
    }
    let mut src = col().role("list").label("Sources").mt(14.0).pl(18.0);
    for s in copy::GUIDE_SOURCES {
        src = src.child(
            text(format!("• {s}"))
                .role("listitem")
                .font(sz(ty::BODY, 13.0))
                .color(ui.c.soft)
                .wrap(),
        );
    }
    col()
        .w_full()
        .child(
            text(copy::GUIDE_LEDE)
                .font(sz(ty::BODY, 15.0).lh(22.5))
                .wrap()
                .mb(14.0),
        )
        .child(terms)
        .child(
            text(copy::GUIDE_MINE)
                .font(sz(ty::BODY, 14.0).lh(21.0))
                .color(rgb(0x0F2A26))
                .wrap()
                .mt(14.0)
                .py(12.0)
                .px(14.0)
                .radius(12.0)
                .fill(rgb(WATER_TINT)),
        )
        .child(src)
}

/// The inner width of the right column, its share of the two-column grid, for content that
/// picks its own column count (main's auto-fit guide).
fn right_width(ui: &Ui, stacked: bool) -> f32 {
    let px = if stacked { 24.0 } else { 32.0 };
    let inner = ui.width.min(1080.0 + 2.0 * px) - 2.0 * px;
    if stacked {
        inner
    } else {
        ((inner - 20.0) / 2.1).max(0.0)
    }
}

/// A fold's own horizontal padding (`px(18.0)` on each side) plus its border.
const FOLD_PAD: f32 = 39.0;

/// The whole tab: two columns on a wide window, one under 1000 points.
pub(super) fn page<S: Host>(s: &S, ui: &Ui, layer: &mut Vec<El>) -> El {
    let narrow = ui.width <= 820.0;
    let stacked = ui.width <= 1000.0;
    let left = col()
        .key("water/col-left")
        .w_full()
        .min_w(0.0)
        .gap(20.0)
        .child(summary(s, ui, narrow))
        .child(amount(s, ui))
        .child(drinks(s, ui));
    let right = col()
        .key("water/col-right")
        .w_full()
        .min_w(0.0)
        .gap(20.0)
        .child(target(s, ui))
        .child(reminders(s, ui, layer))
        .child(fold::<S>(
            ui,
            "water/servings-fold",
            "Your servings",
            s.water().servings_open,
            |w| w.servings_open = !w.servings_open,
            servings(s, ui),
        ))
        .child(fold::<S>(
            ui,
            "water/guide",
            "Why there's no default amount",
            s.water().guide_open,
            |w| w.guide_open = !w.guide_open,
            guide(ui, right_width(ui, stacked) - FOLD_PAD),
        ));
    let columns = if stacked {
        el().w_full()
            .grid_columns(&[GridTrack::new(0.0, 1.0)])
            .gap(20.0)
    } else {
        el().w_full()
            .grid_columns(&[GridTrack::new(0.0, 1.1), GridTrack::new(0.0, 1.0)])
            .gap(20.0)
    };
    let pad = if stacked {
        (76.0, 24.0, 110.0)
    } else {
        (80.0, 32.0, 120.0)
    };
    col()
        .key("water")
        .role("region")
        .label("Water")
        .w_full()
        .h_full()
        .fill(ui.c.paper)
        .child(wt_ui::display::ruled_paper(ui, ui.height).absolute(0.0, 0.0))
        .child(
            col()
                .key("water/scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    col()
                        .w_full()
                        .max_w(1080.0 + 2.0 * pad.1)
                        .self_center()
                        .pt(pad.0)
                        .px(pad.1)
                        .pb(pad.2)
                        .child(columns.child(left).child(right)),
                ),
        )
}
