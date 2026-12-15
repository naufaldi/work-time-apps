//! Optional water reminders and drink logging (PRD D10, P8, US-118; TRD §3.3).
//! Drinks are logged, never total water. There is no default target, nudges come only at
//! break start, at most once per interval since the last nudge or drink, and missed ones
//! never queue. Nothing here touches the timer phase.
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{CmdResult, CommandError};

pub const INTERVALS_MIN: [i64; 3] = [60, 90, 120];
pub const DEFAULT_INTERVAL_MIN: i64 = 60;
pub const TARGET_MAX: i64 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterKind {
    Drank,
    Skip,
}

impl WaterKind {
    fn as_str(self) -> &'static str {
        match self {
            WaterKind::Drank => "drank",
            WaterKind::Skip => "skip",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaterSettings {
    pub enabled: bool,
    pub interval_min: i64,
    pub target: Option<i64>,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_min: DEFAULT_INTERVAL_MIN,
            target: None,
        }
    }
}

impl WaterSettings {
    pub fn validate(self) -> CmdResult<Self> {
        if !INTERVALS_MIN.contains(&self.interval_min) {
            return Err(CommandError::Invalid(
                "Remind at most every 60, 90 or 120 minutes.".into(),
            ));
        }
        if let Some(t) = self.target {
            if !(1..=TARGET_MAX).contains(&t) {
                return Err(CommandError::Invalid(format!(
                    "A personal target is 1 to {TARGET_MAX} drinks, or none."
                )));
            }
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WaterNudge {
    pub id: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WaterView {
    pub enabled: bool,
    pub interval_min: i64,
    pub target: Option<i64>,
    pub drinks_today: i64,
    /// The open "Water?" card for the break that is running, if any.
    pub nudge: Option<WaterNudge>,
}

fn meta(conn: &Connection, key: &str) -> CmdResult<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub fn settings(conn: &Connection) -> CmdResult<WaterSettings> {
    let d = WaterSettings::default();
    let enabled = meta(conn, "water_enabled")?.map_or(d.enabled, |v| v == "1");
    let interval_min = meta(conn, "water_interval_min")?
        .and_then(|v| v.parse().ok())
        .filter(|v| INTERVALS_MIN.contains(v))
        .unwrap_or(d.interval_min);
    let target = meta(conn, "water_target")?
        .and_then(|v| v.parse().ok())
        .filter(|v| (1..=TARGET_MAX).contains(v));
    Ok(WaterSettings {
        enabled,
        interval_min,
        target,
    })
}

/// Saves the settings. Turning reminders off retires any open card, so turning them back on
/// never brings an old one back.
pub fn save_settings(conn: &mut Connection, now: i64, s: WaterSettings) -> CmdResult<()> {
    let s = s.validate()?;
    let tx = conn.transaction()?;
    let put = |k: &str, v: String| {
        tx.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![k, v],
        )
    };
    put("water_enabled", if s.enabled { "1" } else { "0" }.into())?;
    if !s.enabled {
        tx.execute(
            "UPDATE water SET answer = 'skip', answered_at = ?1 WHERE kind = 'nudge' AND answer IS NULL",
            [now],
        )?;
    }
    put("water_interval_min", s.interval_min.to_string())?;
    match s.target {
        Some(t) => {
            put("water_target", t.to_string())?;
        }
        None => {
            tx.execute("DELETE FROM meta WHERE key = 'water_target'", [])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Called inside `start_break`'s transaction for a new break. Records one nudge when
/// reminders are on and the interval has passed since the last nudge or drink (P8).
/// Returns whether a nudge was recorded.
pub fn maybe_nudge(tx: &Transaction<'_>, break_id: &str, now: i64) -> CmdResult<bool> {
    let s = settings(tx)?;
    if !s.enabled {
        return Ok(false);
    }
    let last: Option<i64> = tx.query_row(
        "SELECT MAX(at) FROM water WHERE kind IN ('nudge', 'drank')",
        [],
        |r| r.get(0),
    )?;
    if let Some(last) = last {
        if now - last < s.interval_min * 60_000 {
            return Ok(false);
        }
    }
    tx.execute(
        "INSERT INTO water (id, at, kind, break_id) VALUES (?1, ?2, 'nudge', ?3)",
        params![Uuid::now_v7().to_string(), now, break_id],
    )?;
    Ok(true)
}

fn open_nudge(conn: &Connection, break_id: &str) -> CmdResult<Option<WaterNudge>> {
    Ok(conn
        .query_row(
            "SELECT id, at FROM water WHERE kind = 'nudge' AND break_id = ?1 AND answer IS NULL
             ORDER BY at DESC LIMIT 1",
            [break_id],
            |r| {
                Ok(WaterNudge {
                    id: r.get(0)?,
                    at: r.get(1)?,
                })
            },
        )
        .optional()?)
}

/// Answers one "Water?" card, or logs a drink from the panel. A card answer names its
/// nudge and counts only while that nudge is open and belongs to `current_break` (the break
/// that is running), so a replayed or stale answer changes nothing. A drink from the panel
/// always counts and also retires the running break's card, so it can't come back later.
pub fn log(
    conn: &mut Connection,
    now: i64,
    kind: WaterKind,
    nudge_id: Option<&str>,
    current_break: Option<&str>,
) -> CmdResult<()> {
    let tx = conn.transaction()?;
    match nudge_id {
        Some(id) => {
            let answered = match current_break {
                Some(b) => {
                    tx.execute(
                        "UPDATE water SET answer = ?2, answered_at = ?3
                         WHERE id = ?1 AND kind = 'nudge' AND answer IS NULL AND break_id = ?4",
                        params![id, kind.as_str(), now, b],
                    )? == 1
                }
                None => false,
            };
            if answered {
                tx.execute(
                    "INSERT INTO water (id, at, kind) VALUES (?1, ?2, ?3)",
                    params![Uuid::now_v7().to_string(), now, kind.as_str()],
                )?;
            }
        }
        None => {
            if kind != WaterKind::Drank {
                return Err(CommandError::Invalid(
                    "Skip answers a water reminder.".into(),
                ));
            }
            tx.execute(
                "INSERT INTO water (id, at, kind) VALUES (?1, ?2, 'drank')",
                params![Uuid::now_v7().to_string(), now],
            )?;
            if let Some(b) = current_break {
                tx.execute(
                    "UPDATE water SET answer = 'drank', answered_at = ?2
                     WHERE kind = 'nudge' AND answer IS NULL AND break_id = ?1",
                    params![b, now],
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn view(
    conn: &Connection,
    day: (i64, i64),
    current_break: Option<&str>,
) -> CmdResult<WaterView> {
    let s = settings(conn)?;
    let drinks_today: i64 = conn.query_row(
        "SELECT COUNT(*) FROM water WHERE kind = 'drank' AND at >= ?1 AND at < ?2",
        params![day.0, day.1],
        |r| r.get(0),
    )?;
    let nudge = match current_break {
        Some(b) if s.enabled => open_nudge(conn, b)?,
        _ => None,
    };
    Ok(WaterView {
        enabled: s.enabled,
        interval_min: s.interval_min,
        target: s.target,
        drinks_today,
        nudge,
    })
}
