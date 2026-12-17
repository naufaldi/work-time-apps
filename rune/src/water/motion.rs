//! One motion for the whole Water summary, ported from main's `src/lib/water-motion.ts`
//! (b0015af): the glass, the amount, the drink count and the target bar all sit at the same
//! point of a change, along one critically damped spring that never overshoots.

use work_time_core::water::WaterView;

use super::copy::{format_ml, plural};

/// The quantities the summary shows. A drink with no recorded amount adds to `count` and
/// `unknown`, never to `ml`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub ml: f64,
    pub count: f64,
    pub unknown: f64,
    /// Millilitres a full glass stands for.
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub from: Levels,
    pub to: Levels,
    pub p: f64,
    /// Progress per second.
    pub v: f64,
}

/// Spring stiffness: critically damped at this rate it settles in about half a second.
const OMEGA: f64 = 11.0;
const UNKNOWN_STEP: f64 = 0.04;
const UNKNOWN_MAX: f64 = 0.3;

pub fn glass_scale(w: &WaterView) -> f64 {
    let target = w.target_ml.map_or(0.0, |t| t as f64 * 1.15);
    target.max(w.ml_today as f64 * 1.1).max(1500.0)
}

pub fn levels_of(w: &WaterView) -> Levels {
    Levels {
        ml: w.ml_today as f64,
        count: w.drinks_today as f64,
        unknown: w.unknown_today as f64,
        scale: glass_scale(w),
    }
}

pub fn still(levels: Levels) -> Motion {
    Motion {
        from: levels,
        to: levels,
        p: 1.0,
        v: 0.0,
    }
}

fn lerp(a: f64, b: f64, p: f64) -> f64 {
    a + (b - a) * p
}

pub fn shown(m: &Motion) -> Levels {
    Levels {
        ml: lerp(m.from.ml, m.to.ml, m.p),
        count: lerp(m.from.count, m.to.count, m.p),
        unknown: lerp(m.from.unknown, m.to.unknown, m.p),
        scale: lerp(m.from.scale, m.to.scale, m.p),
    }
}

/// The span a change covers, in the unit the eye follows: millilitres, else drinks.
fn span(from: &Levels, to: &Levels) -> f64 {
    if to.ml != from.ml {
        to.ml - from.ml
    } else {
        to.count - from.count + (to.unknown - from.unknown)
    }
}

/// Heads for new levels from wherever the summary is now. With `instant` (reduced motion, a
/// hidden tab, the first paint) it lands there at once. A change in the same direction keeps
/// its speed; a reversal starts from rest, so a count never shows a value that wasn't logged.
pub fn retarget(m: Motion, to: Levels, instant: bool) -> Motion {
    if instant {
        return still(to);
    }
    if to == m.to {
        return m;
    }
    let from = shown(&m);
    if from == to {
        return still(to);
    }
    let before = span(&m.from, &m.to) * m.v;
    let after = span(&from, &to);
    let v = if after == 0.0 {
        0.0
    } else {
        (before / after).clamp(0.0, OMEGA)
    };
    Motion {
        from,
        to,
        p: 0.0,
        v,
    }
}

/// Advances the spring by `dt` seconds; it never overshoots.
pub fn advance(m: Motion, dt: f64) -> Motion {
    if resting(&m) {
        return m;
    }
    let t = dt.max(0.0);
    let x0 = m.p - 1.0;
    let c2 = m.v + OMEGA * x0;
    let decay = (-OMEGA * t).exp();
    let x = (x0 + c2 * t) * decay;
    let v = (m.v - OMEGA * c2 * t) * decay;
    if x.abs() < 2e-3 && v.abs() < 2e-2 {
        return still(m.to);
    }
    Motion {
        p: (1.0 + x).min(1.0),
        v,
        ..m
    }
}

pub fn resting(m: &Motion) -> bool {
    m.p == 1.0 && m.v == 0.0
}

/// The person's goal: a number of drinks, or an amount in ml (never both).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Goal {
    pub target: Option<i64>,
    pub target_ml: Option<i64>,
}

impl Goal {
    pub fn of(w: &WaterView) -> Goal {
        Goal {
            target: w.target,
            target_ml: w.target_ml,
        }
    }
}

/// What one frame of the summary shows. Glass heights are fractions of the glass, bottom up.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub amount: String,
    pub line: String,
    /// Bar fill in percent, or None with no target.
    pub bar: Option<f64>,
    /// Height of the hatched band for drinks with no recorded amount.
    pub unknown_top: f64,
    /// Top of the liquid: the hatched band plus the known amount.
    pub liquid_top: f64,
    /// The amount target's line, or None without one.
    pub target_line: Option<f64>,
}

pub fn frame(levels: &Levels, goal: Goal) -> Frame {
    let ml = levels.ml.max(0.0);
    let count = (levels.count.max(0.0) + 0.5).floor() as i64;
    let unknown_top = (levels.unknown.max(0.0) * UNKNOWN_STEP).min(UNKNOWN_MAX);
    let liquid_top = (unknown_top + ml / levels.scale).min(1.0);
    let have = if goal.target.is_some() {
        levels.count.max(0.0)
    } else {
        ml
    };
    let want = goal.target.or(goal.target_ml);
    let bar = want.map(|w| (have / w as f64 * 100.0).min(100.0));
    Frame {
        amount: format_ml(ml),
        line: line(count, bar, goal),
        bar,
        unknown_top,
        liquid_top,
        target_line: goal.target_ml.map(|t| (t as f64 / levels.scale).min(1.0)),
    }
}

fn line(count: i64, bar: Option<f64>, goal: Goal) -> String {
    if let Some(t) = goal.target {
        return format!("{count} of {} · your target", plural(t, "drink"));
    }
    if let (Some(t), Some(bar)) = (goal.target_ml, bar) {
        return format!(
            "{}% of your {} target · {}",
            (bar + 0.5).floor() as i64,
            format_ml(t as f64),
            plural(count, "drink")
        );
    }
    format!("{} today · no target", plural(count, "drink"))
}

/// The summary line at its widest for a day, so the line keeps its space while it counts.
pub fn widest_line(count: i64, goal: Goal) -> String {
    let digits = count.max(goal.target.unwrap_or(0)).to_string().len().max(2) as u32;
    line(10_i64.pow(digits) - 1, Some(100.0), goal)
}
