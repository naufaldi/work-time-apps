//! Words and numbers Water shows, ported from main's `src/lib/water.ts` (b0015af).

use chrono::{Local, LocalResult, TimeZone, Timelike};
use work_time_core::water::WaterView;

/// "At breaks, no more than every" choices (minutes, label).
pub const INTERVAL_CHOICES: [(i64, &str); 3] = [
    (60, "Every 60 min"),
    (90, "Every 90 min"),
    (120, "Every 2 hours"),
];

/// "On the clock, every" choices (minutes, label).
pub const TIMED_CHOICES: [(i64, &str); 3] = [
    (30, "Every 30 min"),
    (60, "Every 60 min"),
    (90, "Every 90 min"),
];

pub fn plural(n: i64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// Rounds half away from zero, as JavaScript's `Math.round` does for positive values.
fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Formats a number the way JavaScript prints it: no trailing ".0".
fn js_number(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{}", x as i64)
    } else {
        let s = format!("{x:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// An amount in ml, or litres from 1000 ml up ("250 ml", "1.25 L").
pub fn format_ml(ml: f64) -> String {
    if ml >= 1000.0 {
        return format!("{} L", js_number(round(ml / 10.0) / 100.0));
    }
    format!("{} ml", round(ml) as i64)
}

/// What Today and the toasts say: the amount logged first, the drink count alongside, and the
/// person's own target only when they set one. Drinks without an amount add nothing to it.
pub fn water_summary(w: &WaterView) -> String {
    let n = w.drinks_today;
    let drinks = plural(n, "drink");
    if let Some(t) = w.target {
        return format!("{n} of {t} · your target");
    }
    if let Some(t) = w.target_ml {
        return format!(
            "{} of {} · your target",
            format_ml(w.ml_today as f64),
            format_ml(t as f64)
        );
    }
    if n == 0 {
        return "No drinks logged today".into();
    }
    if w.ml_today > 0 {
        format!("{} · {drinks} today", format_ml(w.ml_today as f64))
    } else {
        format!("{drinks} today")
    }
}

/// The header chip's short reading.
pub fn water_chip(w: &WaterView) -> String {
    if let Some(t) = w.target {
        return format!("{}/{t}", w.drinks_today);
    }
    if let Some(t) = w.target_ml {
        let l = |ml: i64| js_number(round(ml as f64 / 100.0) / 10.0);
        return format!("{}/{} L", l(w.ml_today), l(t));
    }
    if w.ml_today > 0 {
        return format!("{} · {}", format_ml(w.ml_today as f64), w.drinks_today);
    }
    w.drinks_today.to_string()
}

/// Progress toward the person's own target in whole percent (capped at 100), or None.
pub fn progress_pct(w: &WaterView) -> Option<i64> {
    let (have, goal) = match (w.target, w.target_ml) {
        (Some(t), _) => (w.drinks_today, t),
        (None, Some(t)) => (w.ml_today, t),
        _ => return None,
    };
    Some((round(have as f64 / goal as f64 * 100.0) as i64).min(100))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderMode {
    Breaks,
    Clock,
    Both,
    Off,
}

impl ReminderMode {
    pub const ALL: [ReminderMode; 4] = [
        ReminderMode::Breaks,
        ReminderMode::Clock,
        ReminderMode::Both,
        ReminderMode::Off,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ReminderMode::Breaks => "breaks",
            ReminderMode::Clock => "clock",
            ReminderMode::Both => "both",
            ReminderMode::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReminderMode::Breaks => "At breaks",
            ReminderMode::Clock => "On the clock",
            ReminderMode::Both => "Both",
            ReminderMode::Off => "Off",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ReminderMode::Breaks => "Only when a Pomodoro break starts. Never interrupts focus.",
            ReminderMode::Clock => "Every few minutes, focus or not.",
            ReminderMode::Both => "Breaks, plus a clock reminder if a break doesn't come.",
            ReminderMode::Off => "Log when you like. No reminders.",
        }
    }

    pub fn of(w: &WaterView) -> ReminderMode {
        match (w.enabled, w.timed_min.is_some()) {
            (true, true) => ReminderMode::Both,
            (true, false) => ReminderMode::Breaks,
            (false, true) => ReminderMode::Clock,
            (false, false) => ReminderMode::Off,
        }
    }
}

/// The reminder settings a mode stands for: (break reminders on, timed minutes). A clock
/// reminder starts at 60 min if none was set.
pub fn settings_for_mode(w: &WaterView, mode: ReminderMode) -> (bool, Option<i64>) {
    let timed = w.timed_min.unwrap_or(60);
    (
        matches!(mode, ReminderMode::Breaks | ReminderMode::Both),
        matches!(mode, ReminderMode::Clock | ReminderMode::Both).then_some(timed),
    )
}

/// "HH:MM" for minutes after midnight.
pub fn minutes_to_clock(m: i64) -> String {
    format!("{:02}:{:02}", (m / 60) % 24, m % 60)
}

/// "H:MM" or "HH:MM" typed by a person, as minutes after midnight.
pub fn clock_to_minutes(v: &str) -> Option<i64> {
    let v = v.trim();
    let (h, rest) = v.split_once(':')?;
    if h.is_empty() || h.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mm = rest.get(..2)?;
    if !mm.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, mm): (i64, i64) = (h.parse().ok()?, mm.parse().ok()?);
    (h <= 23 && mm <= 59).then_some(h * 60 + mm)
}

fn local(ms: i64) -> Option<chrono::DateTime<Local>> {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t),
        LocalResult::None => None,
    }
}

/// A drink's time, local "HH:MM".
pub fn drink_time(ms: i64) -> String {
    local(ms)
        .map(|t| minutes_to_clock(i64::from(t.hour() * 60 + t.minute())))
        .unwrap_or_default()
}

pub fn drink_label(name: Option<&str>, ml: Option<i64>) -> String {
    match (name, ml) {
        (Some(n), _) if !n.is_empty() => n.to_string(),
        (_, None) => "Drink".into(),
        (_, Some(ml)) => format_ml(ml as f64),
    }
}

/// When the next reminder comes, as Rhythm says it.
pub fn next_reminder_text(w: &WaterView, now: i64) -> String {
    let mode = ReminderMode::of(w);
    if mode == ReminderMode::Off {
        return "Reminders are off".into();
    }
    let day = |ms: i64| local(ms).map(|t| t.date_naive());
    let when = |at: i64| {
        if day(at) == day(now) {
            format!("at {}", drink_time(at))
        } else {
            format!("tomorrow at {}", drink_time(at))
        }
    };
    let at_break = match w.next_break_after.filter(|&b| b > now) {
        None => "at your next break".to_string(),
        Some(b) => format!(
            "at the first break after {}",
            when(b).trim_start_matches("at ")
        ),
    };
    if mode == ReminderMode::Breaks {
        return format!("Next reminder {at_break}");
    }
    let timed = match w.next_reminder_at {
        None => "on the clock".to_string(),
        Some(t) if t <= now => "due now".to_string(),
        Some(t) => when(t),
    };
    if mode == ReminderMode::Clock {
        return format!("Next reminder {timed}");
    }
    format!("Next reminder {timed}, or {at_break}")
}

/// The next timed reminder in whole minutes ("in 12 min"), only while it is still ahead.
pub fn minutes_left(w: &WaterView, now: i64) -> Option<String> {
    let at = w.next_reminder_at?;
    w.timed_min?;
    let left = at - now;
    (left > 0).then(|| format!("in {} min", (left + 59_999) / 60_000))
}

/// The full Rhythm line under the reminder settings.
pub fn rhythm_line(w: &WaterView, now: i64) -> String {
    let mode = ReminderMode::of(w);
    let mut line = next_reminder_text(w, now);
    if matches!(mode, ReminderMode::Clock | ReminderMode::Both)
        && let Some(left) = minutes_left(w, now)
    {
        line.push_str(" · ");
        line.push_str(&left);
    }
    line.push('.');
    line
}

pub fn unknown_text(n: i64) -> String {
    if n == 1 {
        "1 drink has no amount recorded, so it isn't in the total.".into()
    } else {
        format!("{n} drinks have no amount recorded, so they aren't in the total.")
    }
}

/// The glass's spoken summary.
pub fn glass_label(w: &WaterView) -> String {
    format!(
        "{}, {} logged",
        plural(w.drinks_today, "drink"),
        format_ml(w.ml_today as f64)
    )
}

/// The summary line with true values, for screen readers.
pub fn true_line(w: &WaterView) -> String {
    if let Some(t) = w.target {
        return format!("{} of {} · your target", w.drinks_today, plural(t, "drink"));
    }
    if let (Some(t), Some(p)) = (w.target_ml, progress_pct(w)) {
        return format!(
            "{p}% of your {} target · {}",
            format_ml(t as f64),
            plural(w.drinks_today, "drink")
        );
    }
    format!("{} today · no target", plural(w.drinks_today, "drink"))
}

pub const TARGET_HINT_NONE: &str = "Without a target, Water shows what you logged and nothing to fill. If a clinician has advised you, follow that.";
pub const TARGET_HINT_SET: &str = "Yours to pick. Shows as progress; nothing nags you to hit it. If a clinician has advised you, follow that.";
pub const RHYTHM_HINT: &str =
    "A drink restarts the countdown. A missed reminder is dropped, never queued.";
pub const SERVINGS_HINT: &str =
    "The selected one is what the header drop and a \"Drank\" answer log.";
pub const HOURS_ORDER: &str = "Work hours must end after they start";
pub const SERVINGS_MAX_TOAST: &str = "Keep at most 12 servings";
pub const SERVING_GONE: &str = "That serving is no longer here.";
pub const SERVING_TAKEN: &str = "That serving is already here.";
pub const OTHER_PROFILE: &str = "Another profile is open now, so that change was not saved.";

/// "Why there's no default amount": (heading, what it counts, paragraphs).
pub const GUIDE_LEDE: &str = "Public health bodies don't give one number for everyone. Needs change with heat, activity, illness, pregnancy and breastfeeding, and they count different things. The figures below are population reference values, not a personal prescription.";
pub const GUIDE_TERMS: [(&str, &str, [&str; 2]); 3] = [
    (
        "Total water",
        "Every drink plus the water in food.",
        [
            "EFSA adequate intake for adults: 2.0 L a day for women, 2.5 L for men, at moderate temperature and activity.",
            "US National Academies: about 2.7 L for women, 3.7 L for men, with roughly 80% from drinks and 20% from food.",
        ],
    ),
    (
        "Fluids (all drinks)",
        "Water, milk, tea, coffee and other drinks.",
        [
            "NHS (Eatwell Guide): aim for 6 to 8 cups or glasses of fluid a day, and enough that pee is pale yellow. Water, lower-fat milk and lower-sugar drinks, tea and coffee included, all count.",
            "National Academies: about 2.2 L (women) and 3.0 L (men) of total beverages, drinking water included.",
        ],
    ),
    (
        "Plain water",
        "Just water.",
        [
            "None of these sources sets a separate daily plain-water number. CDC says intake recommendations vary by age, sex, pregnancy, activity and breastfeeding, and that plain water counts toward total water.",
            "The National Academies say most healthy people meet their needs by letting thirst guide them.",
        ],
    ),
];
pub const GUIDE_MINE: &str = "This app logs what you drink. It has no default target, and any target you set is yours. If a clinician has given you a fluid limit or goal, follow that.";
pub const GUIDE_SOURCES: [&str; 4] = [
    "NHS: Water, drinks and hydration (nhs.uk)",
    "CDC: About Water and Healthier Drinks (cdc.gov)",
    "EFSA: Dietary Reference Values for water, 2010 (efsa.europa.eu)",
    "National Academies: Dietary Reference Intakes, chapter 4 Water, 2005 (nap.edu)",
];
