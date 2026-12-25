use std::{collections::BTreeMap, ops::Range};

use chrono::{Datelike, Days, Local, TimeZone};
use rusqlite::{params, Connection};

use crate::{
    engine::{local_day, Engine},
    history::{day_start, overlap},
    model::{CmdResult, CommandError},
};

pub const MINUTE: i64 = 60_000;
pub const CATEGORIES: [&str; 6] = [
    "Development",
    "Learning",
    "Games",
    "Entertainment",
    "Work",
    "Other",
];

pub enum Sample {
    App(String, i64),
    Locked,
    Unknown,
    Unavailable,
}

type Probe = Box<dyn FnMut() -> Sample + Send>;

pub enum Action {
    Review,
    Enable(Probe),
    Pause,
    Off,
    Ignore(String),
    Restore(String),
    Tag(Range<i64>, &'static str),
    Rule(String, &'static str),
    Delete(Range<i64>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    On,
    Paused,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub range: Range<i64>,
    pub app: String,
    pub category: String,
}

impl Row {
    pub fn label(&self) -> String {
        if self.app.is_empty() {
            return "Away".into();
        }
        let lower = self.app.to_lowercase();
        if [
            "chrome", "safari", "firefox", "edge", "brave", "opera", "chromium", "vivaldi", "arc",
            "zen",
        ]
        .iter()
        .any(|b| lower == *b || lower.ends_with(&format!(" {b}")))
            || matches!(
                lower.as_str(),
                "msedge" | "google chrome canary" | "brave browser"
            )
        {
            format!("{} · site unknown", self.app)
        } else {
            self.app.clone()
        }
    }
}

#[derive(Default, Debug)]
pub struct Review {
    pub status: Status,
    pub monday: String,
    pub wall: i64,
    pub active: i64,
    pub away: i64,
    pub asleep: i64,
    pub ignored: i64,
    pub paused: i64,
    pub untracked: i64,
    pub deleted: i64,
    pub focus: i64,
    pub pomodoros: i64,
    pub covered: i64,
    pub categories: BTreeMap<String, i64>,
    pub apps: BTreeMap<String, i64>,
    pub rows: Vec<Row>,
    pub excluded: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Tracker {
    db: Option<Connection>,
    probe: Option<Probe>,
    status: Status,
    cursor: i64,
    since: i64,
}

fn minute(now: i64) -> i64 {
    now.div_euclid(MINUTE) * MINUTE
}

fn category(app: &str) -> &'static str {
    match app.to_lowercase().as_str() {
        "code" | "visual studio code" | "xcode" | "zed" | "idea" | "cursor" | "terminal"
        | "xterm" => "Development",
        "steam" | "minecraft" | "roblox" | "fortnite" | "robloxplayerbeta" => "Games",
        "youtube" | "netflix" | "spotify" | "vlc" => "Entertainment",
        "duolingo" | "anki" => "Learning",
        "work-time" | "work time" | "slack" | "notion" => "Work",
        _ => "Other",
    }
}

fn clean(app: &str) -> bool {
    !app.trim().is_empty()
        && app.len() <= 160
        && app
            .chars()
            .all(|c| c.is_alphanumeric() || " ._()+-".contains(c))
}

impl Tracker {
    fn stop(&mut self, status: Status) {
        self.probe = None;
        self.status = status;
    }

    pub(crate) fn tick(&mut self, now: i64) {
        let end = minute(now);
        if end <= self.cursor || !matches!(self.status, Status::Paused | Status::On) {
            return;
        }
        if self.record(end).is_err() {
            self.stop(Status::Unavailable)
        }
        self.cursor = end;
    }

    fn record(&mut self, end: i64) -> rusqlite::Result<()> {
        let db = self.db.as_mut().expect("tracking needs an open ledger");
        let tx = db.transaction()?;
        let start = self.cursor.max(end - 7 * 24 * 60 * MINUTE);
        let paused = self.status == Status::Paused;
        if paused || end - start > MINUTE {
            let mut insert =
                tx.prepare("INSERT OR IGNORE INTO activity_segments(at,state) VALUES(?1,?2)")?;
            for at in (start..end).step_by(MINUTE as usize) {
                insert.execute(params![at, if paused { "paused" } else { "asleep" }])?;
            }
            drop(insert);
            return tx.commit();
        }
        if let Some(probe) = self.probe.as_mut() {
            let at = end - MINUTE;
            let (state, app) = match probe() {
                Sample::Unavailable => {
                    self.status = Status::Unavailable;
                    self.probe = None;
                    return tx.commit();
                }
                Sample::Locked => ("asleep", None),
                Sample::App(_, idle) if idle >= 5 * MINUTE => {
                    let from = (end - 5 * MINUTE).max(self.since);
                    tx.execute("UPDATE activity_segments SET state='away',app=NULL,tag=NULL WHERE at>=?1 AND at<?2 AND state IN ('active','ignored')",params![from,end])?;
                    ("away", None)
                }
                Sample::App(app, _) if clean(&app) => {
                    if tx
                        .prepare("SELECT 1 FROM ignored WHERE app=?1")?
                        .exists([&app])?
                    {
                        ("ignored", None)
                    } else {
                        ("active", Some(app))
                    }
                }
                _ => return tx.commit(),
            };
            tx.execute(
                "INSERT OR IGNORE INTO activity_segments(at,state,app) VALUES(?1,?2,?3)",
                params![at, state, app],
            )?;
        }
        tx.commit()
    }
}

impl Engine {
    pub fn activity(&mut self, now: i64, weeks_back: u32, action: Action) -> CmdResult<Review> {
        let now = minute(now);
        let date = Local
            .timestamp_millis_opt(now)
            .single()
            .ok_or_else(invalid)?
            .date_naive();
        let monday = date
            .checked_sub_days(Days::new(
                u64::from(date.weekday().num_days_from_monday()) + 7 * u64::from(weeks_back),
            ))
            .ok_or_else(invalid)?;
        let next = monday + Days::new(7);
        let from = day_start(monday);
        let to = day_start(next).min(now);
        if self.activity.db.is_none() {
            let db = match self.conn().path().filter(|p| !p.is_empty()) {
                Some(path) => {
                    Connection::open(std::path::Path::new(path).with_extension("activity.sqlite3"))?
                }
                None => Connection::open_in_memory()?,
            };
            db.execute_batch("PRAGMA secure_delete=ON;
                CREATE TABLE IF NOT EXISTS activity_segments(at INTEGER PRIMARY KEY, state TEXT NOT NULL, app TEXT, tag TEXT);
                CREATE TABLE IF NOT EXISTS category_rules(app TEXT PRIMARY KEY, category TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS ignored(app TEXT PRIMARY KEY);")?;
            self.activity.db = Some(db);
        }
        let tracker = &mut self.activity;
        match action {
            Action::Enable(mut probe) => {
                if matches!(probe(), Sample::Unavailable) {
                    tracker.stop(Status::Unavailable);
                } else {
                    tracker.status = Status::On;
                    tracker.probe = Some(probe);
                    tracker.since = now;
                    tracker.cursor = now;
                }
            }
            Action::Pause if tracker.status == Status::On => {
                tracker.stop(Status::Paused);
                tracker.cursor = now;
            }
            Action::Off => tracker.stop(Status::Off),
            Action::Review | Action::Pause => (),
            other => edit(tracker.db.as_mut().unwrap(), from..to, other)?,
        }
        let tracker = &self.activity;
        let db = tracker.db.as_ref().unwrap();
        let mut report=Review{
            status:tracker.status,
            monday:monday.to_string(),
            wall:(to-from)/MINUTE,
            excluded:db.prepare("SELECT app FROM ignored ORDER BY app")?
                .query_map([],|r|r.get(0))?.collect::<Result<_,_>>()?,
            pomodoros:self.conn().query_row(
                "SELECT COUNT(*) FROM sessions WHERE outcome='completed' AND credit_day>=?1 AND credit_day<?2",
                params![monday.to_string(),next.to_string()],|r|r.get(0))?,
            ..Default::default()
        };
        let mut query = db.prepare(
            "SELECT at,state,s.app,COALESCE(tag,category) FROM activity_segments s
             LEFT JOIN category_rules USING(app) WHERE at>=?1 AND at<?2 ORDER BY at DESC",
        )?;
        let mut rows = query.query(params![from, to])?;
        let mut deleted = Vec::new();
        while let Some(row) = rows.next()? {
            let at: i64 = row.get(0)?;
            let app = row.get::<_, Option<String>>(2)?.unwrap_or_default();
            let tag = row.get::<_, Option<String>>(3)?;
            let label = match row.get::<_, String>(1)?.as_str() {
                "deleted" => {
                    report.deleted += 1;
                    deleted.push(at);
                    continue;
                }
                "paused" => {
                    report.paused += 1;
                    continue;
                }
                "asleep" => {
                    report.asleep += 1;
                    continue;
                }
                "ignored" => {
                    report.ignored += 1;
                    continue;
                }
                "away" => {
                    report.away += 1;
                    tag.unwrap_or_default()
                }
                "active" => {
                    let label = tag.unwrap_or_else(|| category(&app).into());
                    *report.categories.entry(label.clone()).or_default() += 1;
                    *report.apps.entry(app.clone()).or_default() += 1;
                    report.active += 1;
                    label
                }
                _ => continue,
            };
            if let Some(last) = report.rows.last_mut() {
                if last.range.start == at + MINUTE
                    && last.app == app
                    && last.category == label
                    && local_day(at) == local_day(last.range.start)
                {
                    last.range.start = at;
                    continue;
                }
            }
            report.rows.push(Row {
                range: at..at + MINUTE,
                app,
                category: label,
            });
        }
        report.untracked = report.wall
            - report.active
            - report.away
            - report.ignored
            - report.paused
            - report.asleep
            - report.deleted;
        let mut focus = 0;
        let mut removed = 0;
        for session in self.finished_sessions(from, to)? {
            focus += session.counted_in(from, to);
            for seg in session.segments {
                for at in &deleted {
                    removed += overlap(seg.start, seg.end, *at, *at + MINUTE);
                }
            }
        }
        report.focus = focus / MINUTE;
        report.covered = (focus - removed) / MINUTE;
        Ok(report)
    }
}

fn invalid() -> CommandError {
    CommandError::Invalid("Choose a valid activity range or category.".into())
}

fn edit(db: &mut Connection, week: Range<i64>, action: Action) -> CmdResult<()> {
    let valid = |r: &Range<i64>| {
        week.contains(&r.start)
            && r.end <= week.end
            && r.start < r.end
            && minute(r.start) == r.start
            && minute(r.end) == r.end
    };
    let tx = db.transaction()?;
    match action {
        Action::Tag(r, label) if valid(&r) && CATEGORIES.contains(&label) => {
            tx.execute("UPDATE activity_segments SET tag=?1 WHERE at>=?2 AND at<?3 AND state IN ('active','away')",params![label,r.start,r.end])?;
        }
        Action::Delete(r) if valid(&r) => {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO activity_segments(at,state) VALUES(?1,'deleted')",
            )?;
            for at in r.step_by(MINUTE as usize) {
                stmt.execute([at])?;
            }
        }
        Action::Rule(app, label) if clean(&app) && CATEGORIES.contains(&label) => {
            tx.execute(
                "INSERT OR REPLACE INTO category_rules VALUES(?1,?2)",
                params![app, label],
            )?;
        }
        Action::Ignore(app) if clean(&app) => {
            tx.execute("INSERT OR IGNORE INTO ignored VALUES(?1)", [&app])?;
            tx.execute("DELETE FROM category_rules WHERE app=?1", [&app])?;
            tx.execute(
                "UPDATE activity_segments SET state='ignored',app=NULL,tag=NULL WHERE app=?1",
                [&app],
            )?;
        }
        Action::Restore(app) => {
            tx.execute("DELETE FROM ignored WHERE app=?1", [app])?;
        }
        _ => return Err(invalid()),
    }
    tx.commit()?;
    Ok(())
}
