//! Export (US-121, TRD §6.1): the active profile's finished work as CSV or JSON. Day totals
//! come from History's own counting, so a spreadsheet adds up to what History shows. Nothing
//! that identifies the account or this computer is written: no tokens, account or device ids,
//! email, Calendar data or sync bookkeeping.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{Days, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine::{local_day, Engine};
use crate::history::{day_start, overlap, Session};
use crate::model::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Csv,
    Json,
}

/// An export ready to save: its suggested file name and contents.
pub struct Export {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// Where an export was saved, for the renderer.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedExport {
    pub file_name: String,
    pub folder: String,
}

const ALL_FROM: i64 = i64::MIN / 4;
const ALL_TO: i64 = i64::MAX / 4;
const MIN: f64 = 60_000.0;

struct Extra {
    title: Option<String>,
    credit_day: Option<String>,
    /// The to-do the session's Pomodoro and extra focus belong to, as the export may name it:
    /// none when the session ran untitled or its last to-do was deleted.
    credit_task: Option<String>,
}

/// One to-do's part of a finished session: its counted segments, in the order they ran. A
/// to-do that was deleted reads as no to-do (US-128), so its time sits with the session's
/// untitled time.
struct TaskSpan {
    task_id: Option<String>,
    title: Option<String>,
    segments: Vec<(i64, i64)>,
}

impl TaskSpan {
    fn untitled() -> Self {
        Self {
            task_id: None,
            title: None,
            segments: Vec::new(),
        }
    }
}

struct Row {
    date: String,
    kind: &'static str,
    start: i64,
    end: i64,
    id: String,
    ms: i64,
    outcome: &'static str,
    pomodoro: bool,
    task: Option<String>,
    category: String,
    extra_min: i64,
    this_device: bool,
}

#[derive(Default)]
struct DayTotal {
    focus: i64,
    brk: i64,
    partial: i64,
    pomodoros: i64,
}

fn date(day: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()
}

fn days_between(from: i64, to: i64, out: &mut BTreeSet<NaiveDate>) {
    let (Some(mut d), Some(last)) = (date(&local_day(from)), date(&local_day(to))) else {
        return;
    };
    while d <= last {
        out.insert(d);
        match d.checked_add_days(Days::new(1)) {
            Some(n) => d = n,
            None => break,
        }
    }
}

fn local_time(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .earliest()
        .map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

fn iso(ms: i64) -> Value {
    Local
        .timestamp_millis_opt(ms)
        .earliest()
        .map(|t| Value::String(t.to_rfc3339()))
        .unwrap_or(Value::Null)
}

/// The minutes column, one string per row. Within each date and type the rows add up to that
/// day's total exactly: every row gets its own share rounded down to a hundredth of a minute,
/// and the hundredths left over go to the rows with the largest remainders. Without this a day
/// of three 20-second focuses reads 0.99 instead of 1.00.
fn apportioned_minutes(rows: &[Row]) -> Vec<String> {
    const HUNDREDTH_MS: f64 = MIN / 100.0;
    let mut out = vec![String::from("0.00"); rows.len()];
    let mut groups: BTreeMap<(String, &'static str), Vec<usize>> = BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        groups.entry((r.date.clone(), r.kind)).or_default().push(i);
    }
    for (_, group) in groups {
        let total_ms: i64 = group.iter().map(|&i| rows[i].ms).sum();
        let target = (total_ms as f64 / HUNDREDTH_MS).round() as i64;
        let mut hundredths: Vec<i64> = group
            .iter()
            .map(|&i| (rows[i].ms as f64 / HUNDREDTH_MS).floor() as i64)
            .collect();
        let mut left = target - hundredths.iter().sum::<i64>();
        let mut order: Vec<usize> = (0..group.len())
            .filter(|&j| rows[group[j]].ms > 0)
            .collect();
        order.sort_by(|&a, &b| {
            let ra = rows[group[a]].ms as f64 / HUNDREDTH_MS - hundredths[a] as f64;
            let rb = rows[group[b]].ms as f64 / HUNDREDTH_MS - hundredths[b] as f64;
            rb.partial_cmp(&ra)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
        for j in order {
            if left <= 0 {
                break;
            }
            hundredths[j] += 1;
            left -= 1;
        }
        for (j, &i) in group.iter().enumerate() {
            out[i] = format!("{:.2}", hundredths[j] as f64 / 100.0);
        }
    }
    out
}

/// One CSV cell: quoted when needed, and a leading `'` on anything a spreadsheet would run as
/// a formula.
fn cell(v: &str) -> String {
    let v = if v.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{v}")
    } else {
        v.to_string()
    };
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v
    }
}

impl Engine {
    fn session_extras(&self) -> CmdResult<HashMap<String, Extra>> {
        let mut stmt = self.conn().prepare(
            "SELECT s.id, s.credit_day,
                    (SELECT CASE WHEN t.deleted = 0 THEN t.title END
                       FROM segments g LEFT JOIN tasks t ON t.id = g.task_id
                       WHERE g.session_id = s.id ORDER BY g.end DESC, g.id DESC LIMIT 1),
                    (SELECT CASE WHEN t.deleted = 0 THEN t.id END
                       FROM segments g LEFT JOIN tasks t ON t.id = g.task_id
                       WHERE g.session_id = s.id ORDER BY g.end DESC, g.id DESC LIMIT 1)
             FROM sessions s WHERE s.outcome != 'running'",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Extra {
                    credit_day: r.get(1)?,
                    title: r.get(2)?,
                    credit_task: r.get(3)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every finished session's segments grouped by the to-do they ran on, in the order the
    /// to-dos first appear. A session that holds only extra focus gets one untitled span, so
    /// that time has somewhere to sit.
    fn session_spans(&self, sessions: &[Session]) -> CmdResult<HashMap<String, Vec<TaskSpan>>> {
        let mut spans: HashMap<String, Vec<TaskSpan>> = HashMap::new();
        let mut stmt = self.conn().prepare(
            "SELECT g.session_id, g.start, g.end,
                    CASE WHEN t.deleted = 0 THEN t.id END,
                    CASE WHEN t.deleted = 0 THEN t.title END
             FROM segments g
             JOIN sessions s ON s.id = g.session_id
             LEFT JOIN tasks t ON t.id = g.task_id
             WHERE s.outcome != 'running'
             ORDER BY g.session_id, g.start, g.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?;
        for row in rows {
            let (session_id, start, end, task_id, title) = row?;
            let list = spans.entry(session_id).or_default();
            match list.iter_mut().find(|span| span.task_id == task_id) {
                Some(span) => span.segments.push((start, end)),
                None => list.push(TaskSpan {
                    task_id,
                    title,
                    segments: vec![(start, end)],
                }),
            }
        }
        for s in sessions {
            spans
                .entry(s.id.clone())
                .or_insert_with(|| vec![TaskSpan::untitled()]);
        }
        Ok(spans)
    }

    fn pomodoros_by_day(&self) -> CmdResult<BTreeMap<String, i64>> {
        let mut stmt = self.conn().prepare(
            "SELECT credit_day, COUNT(*) FROM sessions
             WHERE outcome = 'completed' AND credit_day IS NOT NULL GROUP BY credit_day",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Day totals and History-style rows, using the same counting as History: one row per
    /// to-do of each session on each local day, so a focus that switched to-do mid-run gives
    /// each to-do its own minutes (NAU-154). The Pomodoro and any extra focus sit on the row
    /// of the to-do the focus finished on.
    fn ledger(&self) -> CmdResult<(BTreeMap<String, DayTotal>, Vec<Row>)> {
        let sessions = self.finished_sessions(ALL_FROM, ALL_TO)?;
        let breaks = self.finished_breaks(ALL_FROM, ALL_TO)?;
        let extras = self.session_extras()?;
        let spans = self.session_spans(&sessions)?;
        let pomodoros = self.pomodoros_by_day()?;

        let mut dates = BTreeSet::new();
        // Each day only looks at the sessions and breaks that touch it, so the ledger stays
        // linear in the work rather than in work × days.
        let mut session_days: BTreeMap<NaiveDate, Vec<usize>> = BTreeMap::new();
        for (i, s) in sessions.iter().enumerate() {
            let mut touched = BTreeSet::new();
            for &(a, b) in &s.segments {
                days_between(a, b, &mut touched);
            }
            if let Some(g) = s.gap_start {
                days_between(g, g, &mut touched);
            }
            for d in touched {
                session_days.entry(d).or_default().push(i);
            }
        }
        let mut break_days: BTreeMap<NaiveDate, Vec<usize>> = BTreeMap::new();
        for (i, b) in breaks.iter().enumerate() {
            let mut touched = BTreeSet::new();
            days_between(b.started_at, b.ended_at, &mut touched);
            for d in touched {
                break_days.entry(d).or_default().push(i);
            }
        }
        dates.extend(session_days.keys().chain(break_days.keys()).copied());
        dates.extend(pomodoros.keys().filter_map(|d| date(d)));

        let mut totals: BTreeMap<String, DayTotal> = BTreeMap::new();
        let mut rows = Vec::new();
        let mut credited_rows: BTreeSet<String> = BTreeSet::new();
        for d in dates {
            let Some(next) = d.checked_add_days(Days::new(1)) else {
                continue;
            };
            let (from, to) = (day_start(d), day_start(next));
            let day = d.format("%Y-%m-%d").to_string();
            let mut t = DayTotal {
                pomodoros: pomodoros.get(&day).copied().unwrap_or(0),
                ..DayTotal::default()
            };
            for &i in session_days.get(&d).map(Vec::as_slice).unwrap_or(&[]) {
                let s = &sessions[i];
                let counted = s.counted_in(from, to);
                if counted == 0 {
                    continue;
                }
                t.focus += counted;
                if !s.completed {
                    t.partial += counted;
                }
                let extra = extras.get(&s.id);
                let credit_day = extra.and_then(|x| x.credit_day.as_deref());
                let credit_task = extra.and_then(|x| x.credit_task.as_deref());
                let pomodoro_day = s.completed && credit_day == Some(day.as_str());
                let gap_on_day = matches!(s.gap_start, Some(g) if g >= from && g < to);
                for span in spans.get(&s.id).map(Vec::as_slice).unwrap_or(&[]) {
                    let credited = span.task_id.as_deref() == credit_task;
                    let extra_min = if credited && gap_on_day {
                        s.extra_min
                    } else {
                        0
                    };
                    // The row spans that to-do's own segments on this day; a row that holds
                    // only extra focus spans the session, as such a row always has.
                    let (mut start, mut end, mut ms) = (i64::MAX, i64::MIN, extra_min * 60_000);
                    for &(a, b) in &span.segments {
                        let clipped = overlap(a, b, from, to);
                        if clipped > 0 {
                            ms += clipped;
                            start = start.min(a.max(from));
                            end = end.max(b.min(to));
                        }
                    }
                    if ms == 0 {
                        continue;
                    }
                    let pomodoro = pomodoro_day && credited;
                    if pomodoro {
                        credited_rows.insert(s.id.clone());
                    }
                    rows.push(Row {
                        date: day.clone(),
                        kind: "focus",
                        start: if start <= end { start } else { s.started_at },
                        end: if start <= end { end } else { s.ended_at },
                        id: s.id.clone(),
                        ms,
                        outcome: if s.completed { "completed" } else { "partial" },
                        pomodoro,
                        task: span.title.clone(),
                        category: s.category.clone(),
                        extra_min,
                        this_device: s.this_device,
                    });
                }
            }
            for &i in break_days.get(&d).map(Vec::as_slice).unwrap_or(&[]) {
                let b = &breaks[i];
                let counted = overlap(b.started_at, b.ended_at, from, to);
                if counted == 0 {
                    continue;
                }
                t.brk += counted;
                rows.push(Row {
                    date: day.clone(),
                    kind: "break",
                    start: b.started_at,
                    end: b.ended_at,
                    id: b.id.clone(),
                    ms: counted,
                    outcome: "",
                    pomodoro: false,
                    task: None,
                    category: "Break".into(),
                    extra_min: 0,
                    this_device: b.this_device,
                });
            }
            if t.focus > 0 || t.brk > 0 || t.pomodoros > 0 {
                totals.insert(day, t);
            }
        }
        // A Pomodoro credited on a day where its session counted no time still gets a row, so
        // the column adds up to History's count.
        for s in sessions.iter().filter(|s| s.completed) {
            let Some(x) = extras.get(&s.id) else { continue };
            let Some(day) = x.credit_day.clone() else {
                continue;
            };
            if credited_rows.contains(&s.id) {
                continue;
            }
            rows.push(Row {
                date: day,
                kind: "focus",
                start: s.started_at,
                end: s.ended_at,
                id: s.id.clone(),
                ms: 0,
                outcome: "completed",
                pomodoro: true,
                task: x.title.clone(),
                category: s.category.clone(),
                extra_min: 0,
                this_device: s.this_device,
            });
        }
        rows.sort_by(|a, b| {
            (
                a.date.as_str(),
                a.start,
                a.id.as_str(),
                a.task.as_deref().unwrap_or_default(),
            )
                .cmp(&(
                    b.date.as_str(),
                    b.start,
                    b.id.as_str(),
                    b.task.as_deref().unwrap_or_default(),
                ))
        });
        Ok((totals, rows))
    }

    fn csv(&self) -> CmdResult<Vec<u8>> {
        let (_, rows) = self.ledger()?;
        let minutes = apportioned_minutes(&rows);
        let mut out = String::from(
            "\u{feff}date,type,start,end,minutes,outcome,pomodoro,task,category,extra_minutes,device\r\n",
        );
        for (r, m) in rows.iter().zip(minutes) {
            let line = [
                r.date.clone(),
                r.kind.to_string(),
                local_time(r.start),
                local_time(r.end),
                m,
                r.outcome.to_string(),
                u8::from(r.pomodoro).to_string(),
                r.task.clone().unwrap_or_default(),
                r.category.clone(),
                r.extra_min.to_string(),
                if r.this_device {
                    "this computer"
                } else {
                    "another computer"
                }
                .to_string(),
            ]
            .iter()
            .map(|c| cell(c))
            .collect::<Vec<_>>()
            .join(",");
            out.push_str(&line);
            out.push_str("\r\n");
        }
        Ok(out.into_bytes())
    }

    fn json(&self, now: i64) -> CmdResult<Vec<u8>> {
        let (totals, _) = self.ledger()?;
        let conn = self.conn();
        let offset_minutes = Local
            .timestamp_millis_opt(now)
            .earliest()
            .map(|t| t.offset().local_minus_utc() / 60)
            .unwrap_or(0);
        let days: Vec<Value> = totals
            .iter()
            .map(|(d, t)| {
                json!({
                    "date": d,
                    "focusMs": t.focus,
                    "focusMinutes": t.focus / 60_000,
                    "breakMs": t.brk,
                    "breakMinutes": t.brk / 60_000,
                    "partialMs": t.partial,
                    "partialMinutes": t.partial / 60_000,
                    "pomodoros": t.pomodoros,
                })
            })
            .collect();
        let mut stmt = conn.prepare(
            "SELECT id, title, estimate, created_at, done_at FROM tasks WHERE deleted = 0
             ORDER BY created_at, id",
        )?;
        let tasks: Vec<Value> = stmt
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "estimate": r.get::<_, Option<i64>>(2)?,
                    "createdAt": iso(r.get(3)?),
                    "doneAt": r.get::<_, Option<i64>>(4)?.map(iso),
                }))
            })?
            .collect::<Result<_, _>>()?;
        let extras = self.session_extras()?;
        let finished = self.finished_sessions(ALL_FROM, ALL_TO)?;
        let spans = self.session_spans(&finished)?;
        let mut seg_stmt = conn.prepare(
            "SELECT g.start, g.end, CASE WHEN t.deleted = 0 THEN t.id END
             FROM segments g LEFT JOIN tasks t ON t.id = g.task_id
             WHERE g.session_id = ?1 ORDER BY g.start, g.id",
        )?;
        let mut sessions = Vec::new();
        for s in finished {
            let segments: Vec<Value> = seg_stmt
                .query_map([&s.id], |r| {
                    Ok(json!({
                        "start": iso(r.get(0)?),
                        "end": iso(r.get(1)?),
                        "taskId": r.get::<_, Option<String>>(2)?,
                    }))
                })?
                .collect::<Result<_, _>>()?;
            let x = extras.get(&s.id);
            let credit_task = x.and_then(|x| x.credit_task.as_deref());
            // The session's time per to-do (NAU-154), the same grouping as the CSV rows: the
            // extra focus sits on the to-do the focus finished on, and the entries add up to
            // the session's own focus.
            let task_time: Vec<Value> = spans
                .get(&s.id)
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .map(|span| {
                    let segs: i64 = span.segments.iter().map(|&(a, b)| (b - a).max(0)).sum();
                    let extra = if span.task_id.as_deref() == credit_task {
                        s.extra_min * 60_000
                    } else {
                        0
                    };
                    json!({
                        "taskId": span.task_id.as_deref(),
                        "task": span.title.as_deref(),
                        "focusMs": segs + extra,
                    })
                })
                .collect();
            sessions.push(json!({
                "id": s.id,
                "start": iso(s.started_at),
                "end": iso(s.ended_at),
                "outcome": if s.completed { "completed" } else { "partial" },
                "pomodoroDay": if s.completed { x.and_then(|x| x.credit_day.clone()) } else { None },
                "task": x.and_then(|x| x.title.clone()),
                "category": s.category,
                "focusMs": s.counted_in(ALL_FROM, ALL_TO),
                "extraMinutes": s.extra_min,
                "device": if s.this_device { "this computer" } else { "another computer" },
                "segments": segments,
                "taskTime": task_time,
            }));
        }
        let breaks: Vec<Value> = self
            .finished_breaks(ALL_FROM, ALL_TO)?
            .into_iter()
            .map(|b| {
                json!({
                    "id": b.id,
                    "start": iso(b.started_at),
                    "end": iso(b.ended_at),
                    "device": if b.this_device { "this computer" } else { "another computer" },
                })
            })
            .collect();
        let mut water_stmt = conn.prepare(
            "SELECT at, kind, ml, name FROM water WHERE kind IN ('drank', 'skip') ORDER BY at, id",
        )?;
        let water: Vec<Value> = water_stmt
            .query_map([], |r| {
                Ok(json!({
                    "at": iso(r.get(0)?),
                    "kind": r.get::<_, String>(1)?,
                    "ml": r.get::<_, Option<i64>>(2)?,
                    "name": r.get::<_, Option<String>>(3)?,
                }))
            })?
            .collect::<Result<_, _>>()?;
        let doc = json!({
            "format": "work-time-export",
            "version": 1,
            "exportedAt": iso(now),
            "timeZoneOffsetMinutes": offset_minutes,
            "days": days,
            "tasks": tasks,
            "sessions": sessions,
            "breaks": breaks,
            "waterLogs": water,
        });
        Ok(serde_json::to_vec_pretty(&doc)?)
    }

    /// The active profile's finished work, ready to save.
    pub fn export(&self, format: ExportFormat, now: i64) -> CmdResult<Export> {
        let (ext, bytes) = match format {
            ExportFormat::Csv => ("csv", self.csv()?),
            ExportFormat::Json => ("json", self.json(now)?),
        };
        Ok(Export {
            file_name: format!("work-time-{}.{ext}", local_day(now)),
            bytes,
        })
    }
}

/// Saves an export in `dir` under its name, or "name (2)", "name (3)"… so an earlier export is
/// never overwritten. The file appears whole: contents go to a temporary file this call creates
/// under a unique name, and only files this call created are ever removed.
pub fn save(dir: &Path, export: &Export) -> std::io::Result<PathBuf> {
    if !dir.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "folder not found",
        ));
    }
    let (stem, ext) = export
        .file_name
        .rsplit_once('.')
        .unwrap_or((export.file_name.as_str(), ""));
    for n in 1..1000 {
        let name = if n == 1 {
            export.file_name.clone()
        } else {
            format!("{stem} ({n}).{ext}")
        };
        let target = dir.join(&name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        let tmp = dir.join(format!(".{name}.{}.part", uuid::Uuid::now_v7().simple()));
        let file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(f) => f,
            Err(e) => {
                // Nothing was written through this name, so whatever is there stays.
                let _ = std::fs::remove_file(&target);
                return Err(e);
            }
        };
        let mut file = file;
        let written = file
            .write_all(&export.bytes)
            .and_then(|_| file.sync_all())
            .and_then(|_| std::fs::rename(&tmp, &target));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_file(&target);
            return Err(e);
        }
        return Ok(target);
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "too many exports with this name",
    ))
}
