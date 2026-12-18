//! History's words and numbers, ported from main's `src/lib/format.ts` and `src/lib/edits.ts`
//! (b0015af). Pure functions over the engine's read model, so the screen and its tests agree.

use chrono::{Datelike, Days, Local, LocalResult, NaiveDate, TimeZone, Timelike};
use work_time_core::model::{DayHistory, HistoryEntry, TaskView};

const MIN: i64 = 60_000;

/// The picker's value for "no to-do"; a real to-do id never starts with it.
pub const UNTITLED: &str = "__untitled";

/// History durations, as US-119 writes them: "25min", "0min", "1h 5min". Time under a minute
/// reads "<1min", so a short stop never looks like nothing.
pub fn duration(ms: i64) -> String {
    if ms > 0 && ms < MIN {
        return "<1min".into();
    }
    let m = ms.max(0) / MIN;
    if m < 60 {
        return format!("{m}min");
    }
    let h = m / 60;
    if m % 60 == 0 {
        format!("{h}h")
    } else {
        format!("{h}h {}min", m % 60)
    }
}

/// The strip's short form: "25m", "1h 5m".
pub fn minutes(ms: i64) -> String {
    let m = ms.max(0) / MIN;
    if m < 60 {
        return format!("{m}m");
    }
    let h = m / 60;
    if m % 60 == 0 {
        format!("{h}h")
    } else {
        format!("{h}h {}m", m % 60)
    }
}

/// A day's focus under the strip: "—" before it is known, "<1m" for seconds, else [`minutes`].
pub fn strip_total(focus_ms: Option<i64>) -> String {
    match focus_ms {
        None => "—".into(),
        Some(ms) if ms > 0 && ms < MIN => "<1m".into(),
        Some(ms) => minutes(ms),
    }
}

/// Share of the day's time. Nothing to compare against reads "—", never NaN, ∞ or 100%.
pub fn share(part: i64, total: i64) -> String {
    if part <= 0 || total <= 0 {
        return "—".into();
    }
    format!("{}%", ((part as f64 / total as f64) * 100.0).round() as i64)
}

fn local(ms: i64) -> Option<chrono::DateTime<Local>> {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t),
        LocalResult::None => None,
    }
}

/// Local wall time "09:05".
pub fn hhmm(ms: i64) -> String {
    local(ms)
        .map(|t| format!("{:02}:{:02}", t.hour(), t.minute()))
        .unwrap_or_default()
}

/// "13:58 → 14:23".
pub fn span(start_ms: i64, end_ms: i64) -> String {
    format!("{} → {}", hhmm(start_ms), hhmm(end_ms))
}

/// Local calendar day "YYYY-MM-DD" of an instant.
pub fn local_day(ms: i64) -> String {
    work_time_core::engine::local_day(ms)
}

fn civil(day: &str) -> NaiveDate {
    NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap_or_default()
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Calendar arithmetic on "YYYY-MM-DD", free of time zones and DST.
pub fn shift_day(day: &str, days: i64) -> String {
    let d = civil(day);
    let moved = if days >= 0 {
        d.checked_add_days(Days::new(days.unsigned_abs()))
    } else {
        d.checked_sub_days(Days::new(days.unsigned_abs()))
    };
    ymd(moved.unwrap_or(d))
}

/// Monday of the Mon–Sun week holding `day`.
pub fn week_start_of(day: &str) -> String {
    let back = i64::from(civil(day).weekday().num_days_from_monday());
    shift_day(day, -back)
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The parts of a calendar day the strip and headings print.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayParts {
    pub weekday: &'static str,
    /// "MON".
    pub short: String,
    pub date: u32,
    pub month: &'static str,
    pub year: i32,
}

pub fn day_parts(day: &str) -> DayParts {
    let d = civil(day);
    let weekday = WEEKDAYS[d.weekday().num_days_from_monday() as usize];
    DayParts {
        weekday,
        short: weekday[..3].to_uppercase(),
        date: d.day(),
        month: MONTHS[d.month0() as usize],
        year: d.year(),
    }
}

/// "Monday, 14 December 2026".
pub fn long_day(day: &str) -> String {
    let p = day_parts(day);
    format!("{}, {} {} {}", p.weekday, p.date, p.month, p.year)
}

/// "14–20 Dec 2026", or "28 Dec – 3 Jan 2027" across months.
pub fn week_range(week_start: &str) -> String {
    let a = day_parts(week_start);
    let b = day_parts(&shift_day(week_start, 6));
    let mon = |m: &str| m[..3].to_owned();
    if a.month == b.month {
        return format!("{}–{} {} {}", a.date, b.date, mon(b.month), b.year);
    }
    let left = if a.year == b.year {
        format!("{} {}", a.date, mon(a.month))
    } else {
        format!("{} {} {}", a.date, mon(a.month), a.year)
    };
    format!("{left} – {} {} {}", b.date, mon(b.month), b.year)
}

/// A strip day's accessible name: "Monday 14 December, 25min focus, today".
pub fn strip_label(day: &str, focus_ms: Option<i64>, today: &str) -> String {
    let p = day_parts(day);
    let focus = focus_ms
        .map(|ms| format!(", {} focus", duration(ms)))
        .unwrap_or_default();
    let is_today = if day == today { ", today" } else { "" };
    format!("{} {} {}{focus}{is_today}", p.weekday, p.date, p.month)
}

/// What the day's sentence says: nothing counted, or how long the person focused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sentence {
    Nothing(String),
    /// "You focused" `amount` `when`.
    Focused {
        amount: String,
        when: String,
    },
}

pub fn sentence(d: &DayHistory, is_today: bool) -> Sentence {
    let when = if is_today {
        "today".to_owned()
    } else {
        format!("on {}", day_parts(&d.day).weekday)
    };
    if d.focus_ms == 0 && d.break_ms == 0 {
        return Sentence::Nothing(if is_today {
            "Nothing counted today yet.".into()
        } else {
            format!("Nothing counted {when}.")
        });
    }
    Sentence::Focused {
        amount: duration(d.focus_ms),
        when: format!("{when}."),
    }
}

/// An entry's title: "Break", the to-do it counts toward, or "Untitled focus".
pub fn entry_title(x: &HistoryEntry) -> String {
    if x.kind == "break" {
        return "Break".into();
    }
    x.task_title
        .clone()
        .unwrap_or_else(|| "Untitled focus".into())
}

fn device(x: &HistoryEntry) -> &'static str {
    if x.this_device {
        "This device"
    } else {
        "Other device"
    }
}

/// The small line under an entry's duration: "This device · partial · +5min edited".
pub fn entry_meta(x: &HistoryEntry) -> String {
    let mut meta = vec![device(x).to_owned()];
    if x.outcome == Some("partial") {
        meta.push("partial".into());
    }
    if x.extra_min > 0 {
        meta.push(format!("+{}min edited", x.extra_min));
    }
    meta.join(" · ")
}

/// An entry's accessible name: "Untitled focus: 09:00 → 09:25 · General · 25min · This device".
pub fn entry_label(x: &HistoryEntry) -> String {
    format!(
        "{}: {} · {} · {} · {}",
        entry_title(x),
        span(x.start_ms, x.end_ms),
        x.category,
        duration(x.counted_ms),
        entry_meta(x)
    )
}

/// The edit dialog's description line.
pub fn edit_description(x: &HistoryEntry) -> String {
    format!(
        "{} · {} · {} · {}",
        entry_title(x),
        span(x.start_ms, x.end_ms),
        duration(x.counted_ms),
        device(x)
    )
}

/// One choice in the to-do picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskChoice {
    pub id: String,
    pub label: String,
}

/// To-do choices for one History entry (US-120): untitled first, then the profile's to-dos. A
/// to-do the ledger no longer lists (archived) stays visible as the current value, so the
/// picker never shows an empty selection for a session that still points at it.
pub fn task_choices(tasks: &[TaskView], current: &HistoryEntry) -> Vec<TaskChoice> {
    let mut choices = vec![TaskChoice {
        id: UNTITLED.into(),
        label: "Untitled".into(),
    }];
    for t in tasks {
        choices.push(TaskChoice {
            id: t.id.clone(),
            label: if t.done_at.is_none() {
                t.title.clone()
            } else {
                format!("{} (done)", t.title)
            },
        });
    }
    if let (Some(id), Some(title)) = (&current.task_id, &current.task_title)
        && !choices.iter().any(|c| &c.id == id)
    {
        choices.push(TaskChoice {
            id: id.clone(),
            label: title.clone(),
        });
    }
    choices
}

/// A whole, non-negative number of minutes as main's `Number` reads it ("5", "5.0", "5e0").
pub fn whole_minutes(value: &str) -> Option<i64> {
    let raw = value.trim();
    let n = raw.parse::<f64>().ok()?;
    (!raw.is_empty() && n.is_finite() && n.fract() == 0.0 && n >= 0.0 && n <= i64::MAX as f64)
        .then_some(n as i64)
}

/// Why the engine would refuse an extra-focus value (US-110), or None when it is fine.
pub fn extra_minutes_error(value: &str, max_minutes: i64) -> Option<String> {
    let Some(n) = whole_minutes(value) else {
        return Some("Enter whole minutes, 0 or more.".into());
    };
    if n > max_minutes {
        return Some(format!(
            "Up to {max_minutes} min, the time since focus ended."
        ));
    }
    None
}

/// Why the engine would refuse a category (P15), in the engine's own words.
pub fn category_error(value: &str) -> Option<String> {
    work_time_core::engine::validate_category(value)
        .err()
        .map(|e| e.to_string())
}

/// Why this focus has no extra focus to edit, when it has none.
pub fn no_extra_reason(x: &HistoryEntry) -> &'static str {
    if x.gap_id.is_some() {
        "Extra focus can be added once the time after 25:00 has ended."
    } else if x.outcome == Some("partial") {
        "This focus was stopped before 25:00, so it has no extra focus to edit."
    } else {
        "No time after 25:00 was kept for this focus, so it has no extra focus to edit."
    }
}
