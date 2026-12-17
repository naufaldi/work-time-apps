//! Words and time rules from main's `src/lib/calendar.ts` and `src/views/Calendar.tsx`
//! (b0015af), so the native strip says exactly what the Tauri app says.

use chrono::{Local, LocalResult, TimeZone};

use super::filter::Meeting;
use super::service::CalendarView;

/// How many meetings the strip lists before "+N more later".
pub const SHOWN: usize = 4;

pub const PENDING_NOTE: &str = "Pick your Google account in the browser window that just opened. The timer keeps running here.";
pub const SIGNED_OUT_NOTE: &str = "Calendar belongs to your Work Time account. Sign in first, then connect the Google account whose meetings you want to see. Signed out, Work Time doesn\u{2019}t contact Google.";
pub const OFFER_NOTE: &str = "Optional. Work Time lists your upcoming meetings in Today and never creates, edits or deletes events. Meetings never count as focus.";
pub const PANEL_TITLE: &str = "Google Calendar";
pub const PANEL_DESCRIPTION: &str =
    "Read-only, and separate from your Work Time sign-in. Google asks you which account to use.";
pub const CONNECT: &str = "Connect Google Calendar";

fn local(ms: i64) -> Option<chrono::DateTime<Local>> {
    match Local.timestamp_millis_opt(ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t),
        LocalResult::None => None,
    }
}

/// Local wall time "09:05".
pub fn hhmm(ms: i64) -> String {
    local(ms)
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default()
}

/// "14:00\u{2013}14:30 \u{b7} Design review" in local time.
pub fn meeting_line(m: &Meeting) -> String {
    format!(
        "{}\u{2013}{} \u{b7} {}",
        hhmm(m.start_ms),
        hhmm(m.end_ms),
        m.title
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tag {
    Now,
    Tomorrow,
}

impl Tag {
    pub fn text(self) -> &'static str {
        match self {
            Tag::Now => "now",
            Tag::Tomorrow => "Tomorrow",
        }
    }
}

/// "now" while it runs, "Tomorrow" for a meeting starting on a later local day, else nothing.
pub fn meeting_tag(m: &Meeting, now: i64) -> Option<Tag> {
    if m.start_ms <= now && now < m.end_ms {
        return Some(Tag::Now);
    }
    let day = |ms| local(ms).map(|t| t.date_naive());
    match (day(m.start_ms), day(now)) {
        (Some(a), Some(b)) if a > b => Some(Tag::Tomorrow),
        _ => None,
    }
}

/// The first instant of the next local day after `now`.
pub fn next_local_midnight(now: i64) -> Option<i64> {
    let day = local(now)?.date_naive() + chrono::Days::new(1);
    match Local.from_local_datetime(&day.and_time(chrono::NaiveTime::MIN)) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some(t.timestamp_millis()),
        LocalResult::None => None,
    }
}

/// Meetings still worth showing at `now` (the list can outlive a meeting between refreshes).
pub fn upcoming(view: &CalendarView, now: i64) -> Vec<&Meeting> {
    view.meetings.iter().filter(|m| m.end_ms > now).collect()
}

/// Scene's quiet hint for the next meeting (US-133): "Meeting at 14:00" in local time.
pub fn meeting_hint(m: &Meeting) -> String {
    format!("Meeting at {}", hhmm(m.start_ms))
}

/// The one meeting Scene hints at: the first that has not ended, only while this account's
/// Calendar is connected and the list is current. An offline list stays in Today's strip,
/// marked, and is not hinted on Scene.
pub fn next_meeting(view: &CalendarView, now: i64) -> Option<&Meeting> {
    if view.status != "connected" || view.stale {
        return None;
    }
    upcoming(view, now).into_iter().next()
}

/// The short status beside "Up next".
pub fn strip_status(view: &CalendarView) -> String {
    match view.status {
        "unavailable" => "Calendar isn\u{2019}t set up in this build".into(),
        "signedOut" => "Sign in to connect Google Calendar".into(),
        "notConnected" => "Not connected".into(),
        "pending" => "Waiting for Google in your browser\u{2026}".into(),
        _ => match view.fetched_at_ms {
            None if view.stale => "Not available".into(),
            None => "Loading meetings\u{2026}".into(),
            Some(at) if view.stale => format!("as of {}", hhmm(at)),
            Some(_) => "Google Calendar \u{b7} read-only".into(),
        },
    }
}

/// The connected note: whose meetings these are and how often they are read.
pub fn connected_note(email: Option<&str>) -> String {
    format!(
        "Showing meetings from {}, read-only. Work Time checks every 5 minutes and when you come back to it, and never changes your calendar.",
        email.unwrap_or("your Google account")
    )
}
