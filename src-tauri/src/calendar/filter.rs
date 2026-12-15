//! P19: what counts as a meeting. Runs on Google's events before caching, and on the cache
//! when it is read.

use chrono::{DateTime, Local, LocalResult, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    pub id: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    /// Google's colour for the event, when it has one.
    pub color: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawTime {
    pub date_time: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawAttendee {
    pub email: Option<String>,
    #[serde(rename = "self")]
    pub is_self: Option<bool>,
    pub resource: Option<bool>,
    pub response_status: Option<String>,
}

/// The fields of a Calendar API event this app reads. Everything is optional: the API's
/// data is untrusted and a malformed event is dropped, never an error.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawEvent {
    pub id: Option<String>,
    pub status: Option<String>,
    pub summary: Option<String>,
    pub event_type: Option<String>,
    pub start: Option<RawTime>,
    pub end: Option<RawTime>,
    pub attendees: Option<Vec<RawAttendee>>,
    pub hangout_link: Option<String>,
    pub conference_data: Option<serde_json::Value>,
    pub color_id: Option<String>,
}

const TITLE_MAX: usize = 200;

/// Google Calendar's fixed event colours (`colorId` 1–11).
pub fn event_color(id: &str) -> Option<&'static str> {
    Some(match id {
        "1" => "#7986cb",
        "2" => "#33b679",
        "3" => "#8e24aa",
        "4" => "#e67c73",
        "5" => "#f6bf26",
        "6" => "#f4511e",
        "7" => "#039be5",
        "8" => "#616161",
        "9" => "#3f51b5",
        "10" => "#0b8043",
        "11" => "#d50000",
        _ => return None,
    })
}

fn timed(t: &Option<RawTime>) -> Option<i64> {
    let s = t.as_ref()?.date_time.as_deref()?;
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp_millis())
}

fn https(u: Option<&str>) -> bool {
    u.map(str::trim)
        .is_some_and(|u| u.starts_with("https://") && u.len() > "https://".len())
}

fn has_video(e: &RawEvent) -> bool {
    let link = https(e.hangout_link.as_deref());
    let conference = e
        .conference_data
        .as_ref()
        .and_then(|c| c.get("entryPoints"))
        .and_then(|p| p.as_array())
        .is_some_and(|p| {
            p.iter().any(|ep| {
                ep.get("entryPointType").and_then(|t| t.as_str()) == Some("video")
                    && https(ep.get("uri").and_then(|u| u.as_str()))
            })
        });
    link || conference
}

/// The minimal P19 evidence kept with each cached meeting, so the same rule runs again when
/// the cache is read. No attendee details are stored.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Facts {
    pub event_type: String,
    pub cancelled: bool,
    pub declined: bool,
    pub other_attendee: bool,
    pub video: bool,
}

/// A meeting as cached on disk: what Today shows plus its P19 facts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CachedMeeting {
    pub meeting: Meeting,
    pub facts: Facts,
}

/// P19: a timed, not-ended, default event that isn't cancelled or declined, with at least one
/// other (non-resource) attendee or a video link.
pub fn eligible(m: &Meeting, f: &Facts, now_ms: i64) -> bool {
    f.event_type == "default"
        && !f.cancelled
        && !f.declined
        && (f.other_attendee || f.video)
        && m.end_ms > m.start_ms
        && m.end_ms > now_ms
}

fn facts(e: &RawEvent) -> Facts {
    let attendees = e.attendees.as_deref().unwrap_or(&[]);
    Facts {
        event_type: e.event_type.clone().unwrap_or_default(),
        cancelled: e.status.as_deref() != Some("confirmed")
            && e.status.as_deref() != Some("tentative"),
        declined: attendees
            .iter()
            .any(|a| a.is_self == Some(true) && a.response_status.as_deref() == Some("declined")),
        other_attendee: attendees.iter().any(|a| {
            a.is_self != Some(true)
                && a.resource != Some(true)
                && a.email.as_deref().is_some_and(|m| m.contains('@'))
        }),
        video: has_video(e),
    }
}

/// Returns the cached form of an event, or `None` when P19 excludes it.
pub fn to_meeting(e: &RawEvent, now_ms: i64) -> Option<CachedMeeting> {
    let meeting = Meeting {
        id: e.id.clone().unwrap_or_default(),
        title: e
            .summary
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .unwrap_or("(No title)")
            .chars()
            .take(TITLE_MAX)
            .collect(),
        start_ms: timed(&e.start)?,
        end_ms: timed(&e.end)?,
        color: e
            .color_id
            .as_deref()
            .and_then(event_color)
            .map(str::to_string),
    };
    let facts = facts(e);
    eligible(&meeting, &facts, now_ms).then_some(CachedMeeting { meeting, facts })
}

pub fn meetings(events: &[RawEvent], now_ms: i64) -> Vec<CachedMeeting> {
    let mut out: Vec<CachedMeeting> = events
        .iter()
        .filter_map(|e| to_meeting(e, now_ms))
        .collect();
    out.sort_by_key(|c| (c.meeting.start_ms, c.meeting.end_ms));
    out
}

/// The end of tomorrow in local time: meetings are listed from now until then.
pub fn window_end(now_ms: i64) -> i64 {
    let today = match Local.timestamp_millis_opt(now_ms) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.date_naive(),
        LocalResult::None => return now_ms + 48 * 3_600_000,
    };
    let after = today + chrono::Days::new(2);
    match Local.from_local_datetime(&after.and_time(NaiveTime::MIN)) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.timestamp_millis(),
        LocalResult::None => now_ms + 48 * 3_600_000,
    }
}

/// The read-side filter: P19 again on the cached facts, plus the time window.
pub fn keep(cached: &[CachedMeeting], now_ms: i64) -> Vec<CachedMeeting> {
    let end = window_end(now_ms);
    let mut out: Vec<CachedMeeting> = cached
        .iter()
        .filter(|c| eligible(&c.meeting, &c.facts, now_ms) && c.meeting.start_ms < end)
        .cloned()
        .collect();
    out.sort_by_key(|c| (c.meeting.start_ms, c.meeting.end_ms));
    out
}

pub fn upcoming(cached: &[CachedMeeting], now_ms: i64) -> Vec<Meeting> {
    keep(cached, now_ms)
        .into_iter()
        .map(|c| c.meeting)
        .collect()
}
