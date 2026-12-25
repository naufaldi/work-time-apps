//! History read model (US-119, P12, P15): the Mon–Sun week strip and one day's timeline and
//! totals, from finished sessions and breaks in the active profile's database only.
use std::collections::HashMap;

use chrono::{Datelike, Days, Local, NaiveDate, NaiveTime, TimeZone};
use rusqlite::params;

use crate::engine::{local_day, Engine};
use crate::model::*;

const BREAK_CATEGORY: &str = "Break";

fn invalid_day() -> CommandError {
    CommandError::Invalid("Pick a day as YYYY-MM-DD.".into())
}

/// A four-digit-year calendar day; the week around it must stay inside chrono's range.
fn parse_day(day: &str) -> CmdResult<NaiveDate> {
    if day.len() != 10 || !day.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(invalid_day());
    }
    NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .ok()
        .filter(|d| d.format("%Y-%m-%d").to_string() == day)
        .ok_or_else(invalid_day)
}

/// Start of a local day in epoch ms. A midnight skipped by a DST change starts at the first
/// valid local time that day.
pub(crate) fn day_start(date: NaiveDate) -> i64 {
    (0..24)
        .find_map(|h| {
            Local
                .from_local_datetime(&date.and_time(NaiveTime::from_hms_opt(h, 0, 0)?))
                .earliest()
        })
        .map(|t| t.timestamp_millis())
        .unwrap_or_default()
}

pub(crate) fn overlap(start: i64, end: i64, from: i64, to: i64) -> i64 {
    (end.min(to) - start.max(from)).max(0)
}

pub(crate) struct Segment {
    pub(crate) start: i64,
    pub(crate) end: i64,
    pub(crate) task_id: Option<String>,
    pub(crate) task_title: Option<String>,
}

pub(crate) struct Session {
    pub(crate) id: String,
    pub(crate) this_device: bool,
    pub(crate) category: String,
    pub(crate) started_at: i64,
    pub(crate) ended_at: i64,
    pub(crate) credit_day: Option<String>,
    pub(crate) completed: bool,
    pub(crate) gap_id: Option<String>,
    pub(crate) gap_start: Option<i64>,
    pub(crate) gap_end: Option<i64>,
    pub(crate) extra_min: i64,
    pub(crate) task_id: Option<String>,
    pub(crate) task_title: Option<String>,
    pub(crate) segments: Vec<Segment>,
}

impl Session {
    pub(crate) fn counted_in(&self, from: i64, to: i64) -> i64 {
        let segs: i64 = self
            .segments
            .iter()
            .map(|seg| overlap(seg.start, seg.end, from, to))
            .sum();
        let extra = match self.gap_start {
            Some(g) if g >= from && g < to => self.extra_min * 60_000,
            _ => 0,
        };
        segs + extra
    }
}

pub(crate) struct Break {
    pub(crate) id: String,
    pub(crate) this_device: bool,
    pub(crate) started_at: i64,
    pub(crate) ended_at: i64,
}

impl Engine {
    pub(crate) fn finished_sessions(&self, from: i64, to: i64) -> CmdResult<Vec<Session>> {
        // A to-do that was deleted here or on another computer leaves its sessions untitled
        // (P17): the row stays, and the read treats it as no to-do.
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT s.id, s.device_id, s.category, s.started_at, COALESCE(s.ended_at, s.started_at), s.outcome,
                    s.credit_day, gp.start, COALESCE(gp.extra_min, 0), t.title, gp.id, gp.end, t.id
             FROM sessions s
             LEFT JOIN gaps gp ON gp.session_id = s.id
             LEFT JOIN tasks t ON t.id = (
               SELECT g.task_id FROM segments g WHERE g.session_id = s.id
               ORDER BY g.end DESC, g.id DESC LIMIT 1
             ) AND t.deleted = 0
             WHERE s.outcome != 'running'
               AND (EXISTS (SELECT 1 FROM segments g WHERE g.session_id = s.id AND g.end > ?1 AND g.start < ?2)
                    OR (gp.start >= ?1 AND gp.start < ?2 AND gp.extra_min > 0))
             ORDER BY s.started_at, s.id",
        )?;
        let device = self.device_id();
        let mut sessions = stmt
            .query_map(params![from, to], |r| {
                Ok(Session {
                    id: r.get(0)?,
                    this_device: r.get::<_, String>(1)? == device,
                    category: r.get(2)?,
                    started_at: r.get(3)?,
                    ended_at: r.get(4)?,
                    completed: r.get::<_, String>(5)? == "completed",
                    credit_day: r.get(6)?,
                    gap_start: r.get(7)?,
                    extra_min: r.get(8)?,
                    task_title: r.get(9)?,
                    gap_id: r.get(10)?,
                    gap_end: r.get(11)?,
                    task_id: r.get(12)?,
                    segments: Vec::new(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut seg_stmt = conn.prepare(
            "SELECT g.start, g.end,
                    CASE WHEN t.deleted = 0 THEN t.id END,
                    CASE WHEN t.deleted = 0 THEN t.title END
             FROM segments g LEFT JOIN tasks t ON t.id = g.task_id
             WHERE g.session_id = ?1 ORDER BY g.start, g.id",
        )?;
        for s in &mut sessions {
            s.segments = seg_stmt
                .query_map([&s.id], |r| {
                    Ok(Segment {
                        start: r.get(0)?,
                        end: r.get(1)?,
                        task_id: r.get(2)?,
                        task_title: r.get(3)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
        }
        Ok(sessions)
    }

    pub(crate) fn finished_breaks(&self, from: i64, to: i64) -> CmdResult<Vec<Break>> {
        let mut stmt = self.conn().prepare(
            "SELECT id, device_id, started_at, ended_at FROM breaks
             WHERE ended_at IS NOT NULL AND ended_at > ?1 AND started_at < ?2
             ORDER BY started_at, id",
        )?;
        let device = self.device_id();
        let rows = stmt.query_map(params![from, to], |r| {
            Ok(Break {
                id: r.get(0)?,
                this_device: r.get::<_, String>(1)? == device,
                started_at: r.get(2)?,
                ended_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// The week strip for the Mon–Sun week holding `day`, and `day`'s timeline and totals.
    /// Only finished work counts, as in Today's totals; each minute counts toward one day.
    pub fn history(&self, day: &str, now: i64) -> CmdResult<HistoryWeek> {
        let selected = parse_day(day)?;
        let monday = selected
            .checked_sub_days(Days::new(u64::from(
                selected.weekday().num_days_from_monday(),
            )))
            .ok_or_else(invalid_day)?;
        let dates = (0..8)
            .map(|i| monday.checked_add_days(Days::new(i)))
            .collect::<Option<Vec<NaiveDate>>>()
            .ok_or_else(invalid_day)?;
        let bounds: Vec<i64> = dates.iter().map(|d| day_start(*d)).collect();
        let (from, to) = (bounds[0], bounds[7]);
        let sessions = self.finished_sessions(from, to)?;
        let breaks = self.finished_breaks(from, to)?;

        let days = dates[..7]
            .iter()
            .zip(bounds.windows(2))
            .map(|(d, w)| HistoryDay {
                day: d.format("%Y-%m-%d").to_string(),
                focus_ms: sessions.iter().map(|s| s.counted_in(w[0], w[1])).sum(),
            })
            .collect();

        let i = selected.weekday().num_days_from_monday() as usize;
        let (start, end) = (bounds[i], bounds[i + 1]);
        let mut entries: Vec<HistoryEntry> = Vec::new();
        let mut by_category: HashMap<String, i64> = HashMap::new();
        let (mut focus_ms, mut partial_ms, mut break_ms) = (0, 0, 0);
        for s in &sessions {
            let counted = s.counted_in(start, end);
            if counted == 0 {
                continue;
            }
            focus_ms += counted;
            if !s.completed {
                partial_ms += counted;
            }
            *by_category.entry(s.category.clone()).or_default() += counted;
            let gap_on_day = matches!(s.gap_start, Some(g) if g >= start && g < end);
            entries.push(HistoryEntry {
                id: s.id.clone(),
                kind: "focus",
                start_ms: s.started_at,
                end_ms: s.ended_at,
                counted_ms: counted,
                category: s.category.clone(),
                outcome: Some(if s.completed { "completed" } else { "partial" }),
                task_id: s.task_id.clone(),
                task_title: s.task_title.clone(),
                extra_min: if gap_on_day { s.extra_min } else { 0 },
                gap_id: if gap_on_day { s.gap_id.clone() } else { None },
                max_extra_min: match (s.gap_start, s.gap_end) {
                    (Some(g), Some(e)) if g >= start && g < end => Some((e - g) / 60_000),
                    _ => None,
                },
                this_device: s.this_device,
            });
        }
        for b in &breaks {
            let counted = overlap(b.started_at, b.ended_at, start, end);
            if counted == 0 {
                continue;
            }
            break_ms += counted;
            entries.push(HistoryEntry {
                id: b.id.clone(),
                kind: "break",
                start_ms: b.started_at,
                end_ms: b.ended_at,
                counted_ms: counted,
                category: BREAK_CATEGORY.into(),
                outcome: None,
                task_id: None,
                task_title: None,
                extra_min: 0,
                gap_id: None,
                max_extra_min: None,
                this_device: b.this_device,
            });
        }
        entries.sort_by(|a, b| a.start_ms.cmp(&b.start_ms).then_with(|| a.id.cmp(&b.id)));

        let mut categories: Vec<CategoryTotal> = by_category
            .into_iter()
            .map(|(name, ms)| CategoryTotal {
                name,
                kind: "focus",
                ms,
            })
            .collect();
        categories.sort_by(|a, b| b.ms.cmp(&a.ms).then_with(|| a.name.cmp(&b.name)));
        categories.push(CategoryTotal {
            name: BREAK_CATEGORY.into(),
            kind: "break",
            ms: break_ms,
        });

        let pomodoros: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM sessions WHERE outcome = 'completed' AND credit_day = ?1",
            [day],
            |r| r.get(0),
        )?;
        let tasks_completed: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM tasks WHERE done_at >= ?1 AND done_at < ?2",
            params![start, end],
            |r| r.get(0),
        )?;
        let drinks_logged = crate::water::view(self.conn(), now, (start, end), None)?.drinks_today;

        Ok(HistoryWeek {
            profile: self.profile().to_string(),
            week_start: monday.format("%Y-%m-%d").to_string(),
            today: local_day(now),
            days,
            selected: DayHistory {
                day: day.to_string(),
                focus_ms,
                break_ms,
                partial_ms,
                pomodoros,
                tasks_completed,
                drinks_logged,
                categories,
                entries,
            },
        })
    }
}
