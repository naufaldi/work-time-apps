//! The words and numbers Today shows.

use chrono::{Datelike, Local, LocalResult, NaiveDate, TimeZone, Timelike};
use work_time_core::model::{BREAK_MS, FOCUS_MS, Snapshot, TITLE_MAX, TaskView};

const MIN: i64 = 60_000;

/// Countdown text. Rounds up so 24:59.2 reads 25:00 and 00:00 shows only at the deadline.
pub fn clock(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// "25m", "1h", "1h 5m".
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

/// Local calendar day of an instant.
pub fn local_day(ms: i64) -> NaiveDate {
    local(ms).map(|t| t.date_naive()).unwrap_or_default()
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

fn month(day: NaiveDate) -> &'static str {
    MONTHS[day.month0() as usize]
}

/// Focus durations on Today: "25m", "1h", "<1min". A positive short stop never reads "0m".
fn focus_duration(ms: i64) -> String {
    if ms > 0 && ms < MIN {
        return "<1min".into();
    }
    minutes(ms)
}

/// D5: "took 2 Pomodoros · 58m (10m partial)", or "not started" with no saved focus.
pub fn effort(t: &TaskView) -> String {
    if t.pomodoros == 0 && t.focus_ms <= 0 {
        return "not started".into();
    }
    let unit = if t.pomodoros == 1 {
        "Pomodoro"
    } else {
        "Pomodoros"
    };
    let partial = if t.partial_ms > 0 {
        format!(" ({} partial)", focus_duration(t.partial_ms))
    } else {
        String::new()
    };
    format!(
        "took {} {unit} · {}{partial}",
        t.pomodoros,
        focus_duration(t.focus_ms)
    )
}

/// The static focus-done line: the credited 25 minutes and the actual finish time, never
/// overtime. `gap_start` is the focus deadline.
pub fn completion_line(gap_start: Option<i64>) -> String {
    match gap_start {
        None => "25 min complete".into(),
        Some(at) => format!("25 min complete · finished {}", hhmm(at)),
    }
}

/// A focus that finished on an earlier local day: "Yesterday · 25 min finished at 23:59", or
/// "31 December 2026 · …". None while it finished today.
pub fn past_focus_receipt(finish: Option<i64>, now: i64) -> Option<String> {
    let finish = finish?;
    let day = local_day(finish);
    let today = local_day(now);
    if day >= today {
        return None;
    }
    let date = if today.pred_opt() == Some(day) {
        "Yesterday".to_string()
    } else {
        format!("{} {} {}", day.day(), month(day), day.year())
    };
    Some(format!("{date} · 25 min finished at {}", hhmm(finish)))
}

/// What a running, paused, finished or idle timer shows right now, on the engine's clock. The
/// view never advances the timer; it only reads the snapshot at `now`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Live {
    pub remaining_ms: i64,
    pub progress: f32,
}

pub fn live(s: &Snapshot, now: i64) -> Live {
    let of = |remaining: i64, total: i64| Live {
        remaining_ms: remaining,
        progress: (1.0 - remaining as f32 / total as f32).clamp(0.0, 1.0),
    };
    match s.phase {
        "focus" => {
            let remaining = if s.paused {
                s.remaining_ms.unwrap_or(0)
            } else {
                (s.deadline_ms.unwrap_or(now) - now).max(0)
            };
            of(remaining, FOCUS_MS)
        }
        "focusOver" => of(0, FOCUS_MS),
        "break" => of((s.break_deadline_ms.unwrap_or(now) - now).max(0), BREAK_MS),
        "gapPending" => of(s.remaining_ms.unwrap_or(0), FOCUS_MS),
        _ => of(FOCUS_MS, FOCUS_MS),
    }
}

/// True when the to-do is the subject of the current focus or keep/discard question.
pub fn in_play(s: &Snapshot, task_id: &str) -> bool {
    (s.phase == "focus" || s.phase == "gapPending") && s.task_id.as_deref() == Some(task_id)
}

/// What a delete keeps, in the words the confirmation uses (US-128).
pub fn kept_effort(t: &TaskView) -> String {
    if t.pomodoros == 0 && t.focus_ms <= 0 {
        return "It has no recorded focus yet.".into();
    }
    if t.pomodoros == 0 {
        return format!(
            "Its {} of focus stays in History as untitled.",
            focus_duration(t.focus_ms)
        );
    }
    let unit = if t.pomodoros == 1 {
        "Pomodoro"
    } else {
        "Pomodoros"
    };
    format!(
        "Its {} {unit} and {} stay in History as untitled.",
        t.pomodoros,
        focus_duration(t.focus_ms)
    )
}

/// What deleting the marked to-dos keeps, in the Tidy up bar's words.
pub fn kept_marked(marked: &[&TaskView]) -> String {
    let pomodoros: i64 = marked.iter().map(|t| t.pomodoros).sum();
    let focus_ms: i64 = marked.iter().map(|t| t.focus_ms).sum();
    match (marked.len(), pomodoros) {
        (0, _) => "Strike out what you no longer need.".into(),
        (1, 0) if focus_ms <= 0 => "No recorded focus on it.".into(),
        (_, 0) if focus_ms <= 0 => "No recorded focus on them.".into(),
        (_, 0) => format!(
            "{} of focus stays in History as untitled.",
            focus_duration(focus_ms)
        ),
        (_, n) => format!(
            "{n} {} and {} stay in History as untitled.",
            if n == 1 { "Pomodoro" } else { "Pomodoros" },
            focus_duration(focus_ms)
        ),
    }
}

/// The toast after Tidy up deletes: "Deleted 2 to-dos · 1h 25m kept in History".
pub fn deleted_marked(marked: &[&TaskView]) -> String {
    let focus_ms: i64 = marked.iter().map(|t| t.focus_ms).sum();
    let mut words = format!("Deleted {}", todo_count(marked.len()));
    if focus_ms > 0 {
        words.push_str(&format!(" · {} kept in History", focus_duration(focus_ms)));
    }
    words
}

/// Start fresh's offer (NAU-353): the listed to-dos from before today, split into open and done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreshOffer {
    pub ids: Vec<String>,
    pub open: usize,
    pub done: usize,
}

pub fn fresh_offer(s: &Snapshot) -> Option<FreshOffer> {
    let listed: Vec<&TaskView> = s
        .tasks
        .iter()
        .filter(|t| s.older_task_ids.contains(&t.id))
        .collect();
    if listed.is_empty() {
        return None;
    }
    let done = listed.iter().filter(|t| t.done_at.is_some()).count();
    Some(FreshOffer {
        ids: listed.iter().map(|t| t.id.clone()).collect(),
        open: listed.len() - done,
        done,
    })
}

/// "1 to-do", "3 to-dos".
pub fn todo_count(n: usize) -> String {
    format!("{n} {}", if n == 1 { "to-do" } else { "to-dos" })
}

/// What Start fresh does, in words that match the count.
pub fn fresh_note(n: usize) -> &'static str {
    if n == 1 {
        "Start fresh archives it. Its focus time stays in History, and you can restore it from Archive."
    } else {
        "Start fresh archives them. Their focus time stays in History, and you can restore them from Archive."
    }
}

/// Why a title can't be saved, in the engine's words, or None when it can.
pub fn title_problem(title: &str) -> Option<String> {
    let t = title.trim();
    if t.is_empty() {
        return Some("Give the to-do a title.".into());
    }
    if t.chars().count() > TITLE_MAX {
        return Some(format!("Keep the title under {TITLE_MAX} characters."));
    }
    None
}

/// One local day of the Archive panel.
#[derive(Debug)]
pub struct ArchiveDay<'a> {
    pub day: NaiveDate,
    pub label: String,
    pub tasks: Vec<&'a TaskView>,
}

/// Archived to-dos grouped by the local day they were archived, newest day first, each day in
/// the order given. Labels read "Today", "Yesterday", then "Monday, 14 Dec" (with the year when
/// it isn't this year).
pub fn archive_groups(archived: &[TaskView], now: i64) -> Vec<ArchiveDay<'_>> {
    let today = local_day(now);
    let mut groups: Vec<ArchiveDay<'_>> = Vec::new();
    for t in archived {
        let day = local_day(t.archived_at.unwrap_or(now));
        match groups.iter_mut().find(|g| g.day == day) {
            Some(g) => g.tasks.push(t),
            None => groups.push(ArchiveDay {
                day,
                label: archive_day_label(day, today),
                tasks: vec![t],
            }),
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.day));
    groups
}

fn archive_day_label(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        return "Today".into();
    }
    if today.pred_opt() == Some(day) {
        return "Yesterday".into();
    }
    let weekday = WEEKDAYS[day.weekday().num_days_from_monday() as usize];
    let year = if day.year() == today.year() {
        String::new()
    } else {
        format!(" {}", day.year())
    };
    format!("{weekday}, {} {}{year}", day.day(), &month(day)[..3])
}
