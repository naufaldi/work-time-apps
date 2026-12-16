//! Optional water reminders and drink logging (PRD D10, P8, US-118; TRD §3.3).
//! Drinks are logged, never total water. There is no default target. Break reminders are on
//! by default, at most once per interval since the last nudge or drink, and missed ones never
//! queue. Optional timed reminders fire on the clock, independently of the Pomodoro, never
//! stack, and stop when turned off. Nothing here touches the timer phase.
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{CmdResult, CommandError};

pub const INTERVALS_MIN: [i64; 3] = [60, 90, 120];
pub const DEFAULT_INTERVAL_MIN: i64 = 60;
pub const TIMED_INTERVALS_MIN: [i64; 3] = [30, 60, 90];
pub const TARGET_MAX: i64 = 12;
/// Only a just-logged drink can be undone.
pub const UNDO_WINDOW_MS: i64 = 5 * 60_000;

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
    /// Break reminders ("Reminders at breaks"), default on.
    pub enabled: bool,
    pub interval_min: i64,
    pub target: Option<i64>,
    /// Optional timed reminders: every 30, 60 or 90 minutes, independent of the Pomodoro.
    pub timed_min: Option<i64>,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_min: DEFAULT_INTERVAL_MIN,
            target: None,
            timed_min: None,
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
        if let Some(min) = self.timed_min {
            if !TIMED_INTERVALS_MIN.contains(&min) {
                return Err(CommandError::Invalid(
                    "Timed reminders are off or every 30, 60 or 90 minutes.".into(),
                ));
            }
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
    /// True for a timed reminder, false for a card raised at break start.
    pub timed: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WaterView {
    pub enabled: bool,
    pub interval_min: i64,
    pub target: Option<i64>,
    pub drinks_today: i64,
    /// The open "Water?" card that applies right now, if any.
    pub nudge: Option<WaterNudge>,
    pub timed_min: Option<i64>,
    /// When the next timed reminder is due, while timed reminders are on.
    pub next_reminder_at: Option<i64>,
    /// The drink the header may still offer Undo for (the latest logged one).
    pub last_drink_id: Option<String>,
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
    let timed_min = meta(conn, "water_timed_min")?
        .and_then(|v| v.parse().ok())
        .filter(|v| TIMED_INTERVALS_MIN.contains(v));
    Ok(WaterSettings {
        enabled,
        interval_min,
        target,
        timed_min,
    })
}

/// Saves the settings. Turning break reminders off retires any open break card, and turning
/// timed reminders off retires any open timed card, so turning either back on never brings an
/// old card back. Changing the timed cadence re-anchors the next timed reminder from now.
pub fn save_settings(conn: &mut Connection, now: i64, s: WaterSettings) -> CmdResult<()> {
    let s = s.validate()?;
    let old = settings(conn)?;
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
            "UPDATE water SET answer = 'skip', answered_at = ?1
             WHERE kind = 'nudge' AND break_id IS NOT NULL AND answer IS NULL",
            [now],
        )?;
    }
    put("water_interval_min", s.interval_min.to_string())?;
    match s.timed_min {
        Some(min) => {
            put("water_timed_min", min.to_string())?;
            if s.timed_min != old.timed_min {
                put("water_timed_since", now.to_string())?;
            }
        }
        None => {
            tx.execute("DELETE FROM meta WHERE key = 'water_timed_min'", [])?;
            tx.execute("DELETE FROM meta WHERE key = 'water_timed_since'", [])?;
        }
    }
    if s.timed_min.is_none() {
        tx.execute(
            "UPDATE water SET answer = 'skip', answered_at = ?1
             WHERE kind = 'nudge' AND break_id IS NULL AND answer IS NULL",
            [now],
        )?;
    }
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

/// Called inside `start_break`'s transaction for a new break. Records one break card when
/// break reminders are on, the interval has passed since the last nudge or drink (P8), and no
/// timed card is already open. Returns whether a nudge was recorded.
pub fn maybe_nudge(tx: &Transaction<'_>, break_id: &str, now: i64) -> CmdResult<bool> {
    let s = settings(tx)?;
    if !s.enabled {
        return Ok(false);
    }
    let timed_open = tx
        .query_row(
            "SELECT 1 FROM water WHERE kind = 'nudge' AND break_id IS NULL AND answer IS NULL LIMIT 1",
            [],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if timed_open {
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

fn last_event_at(conn: &Connection) -> CmdResult<Option<i64>> {
    Ok(conn.query_row(
        "SELECT MAX(at) FROM water WHERE kind IN ('nudge', 'drank')",
        [],
        |r| r.get(0),
    )?)
}

fn open_break_nudge(conn: &Connection, break_id: &str) -> CmdResult<Option<WaterNudge>> {
    Ok(conn
        .query_row(
            "SELECT id, at FROM water WHERE kind = 'nudge' AND break_id = ?1 AND answer IS NULL
             ORDER BY at DESC LIMIT 1",
            [break_id],
            |r| {
                Ok(WaterNudge {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    timed: false,
                })
            },
        )
        .optional()?)
}

fn open_timed_nudge(conn: &Connection) -> CmdResult<Option<WaterNudge>> {
    Ok(conn
        .query_row(
            "SELECT id, at FROM water WHERE kind = 'nudge' AND break_id IS NULL AND answer IS NULL
             ORDER BY at DESC LIMIT 1",
            [],
            |r| {
                Ok(WaterNudge {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    timed: true,
                })
            },
        )
        .optional()?)
}

/// The 1 Hz scheduler's timed-reminder input: when timed reminders are on and the cadence has
/// elapsed since the last nudge or drink (or since timed was turned on/changed), records one
/// timed card if no card is already open. Missed intervals never queue or stack. Returns
/// whether a nudge was recorded. Never touches the timer phase.
pub fn tick_timed(conn: &mut Connection, current_break: Option<&str>, now: i64) -> CmdResult<bool> {
    let s = settings(conn)?;
    let Some(min) = s.timed_min else {
        return Ok(false);
    };
    if open_timed_nudge(conn)?.is_some() {
        return Ok(false);
    }
    if let Some(b) = current_break {
        if open_break_nudge(conn, b)?.is_some() {
            return Ok(false);
        }
    }
    let since = meta(conn, "water_timed_since")?.and_then(|v| v.parse::<i64>().ok());
    let anchor = match (last_event_at(conn)?, since) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let Some(anchor) = anchor else {
        return Ok(false);
    };
    if now - anchor < min * 60_000 {
        return Ok(false);
    }
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO water (id, at, kind, break_id) VALUES (?1, ?2, 'nudge', NULL)",
        params![Uuid::now_v7().to_string(), now],
    )?;
    tx.commit()?;
    Ok(true)
}

/// Answers one "Water?" card, or logs a drink from the header/panel. A card answer names its
/// nudge and counts only while that nudge is open; a break card also has to belong to the
/// break that is running, so a replayed or stale answer changes nothing. A timed card can be
/// answered in any phase. A drink from the header/panel always counts and also retires any
/// open break or timed card, so it can't come back later.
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
            let break_of: Option<Option<String>> = tx
                .query_row(
                    "SELECT break_id FROM water WHERE id = ?1 AND kind = 'nudge' AND answer IS NULL",
                    [id],
                    |r| r.get(0),
                )
                .optional()?;
            let allowed = match break_of {
                Some(None) => true,
                Some(Some(b)) => current_break == Some(b.as_str()),
                None => false,
            };
            if allowed {
                let answered = tx.execute(
                    "UPDATE water SET answer = ?2, answered_at = ?3
                     WHERE id = ?1 AND kind = 'nudge' AND answer IS NULL",
                    params![id, kind.as_str(), now],
                )? == 1;
                if answered {
                    tx.execute(
                        "INSERT INTO water (id, at, kind) VALUES (?1, ?2, ?3)",
                        params![Uuid::now_v7().to_string(), now, kind.as_str()],
                    )?;
                }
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
            tx.execute(
                "UPDATE water SET answer = 'drank', answered_at = ?1
                 WHERE kind = 'nudge' AND answer IS NULL AND break_id IS NULL",
                [now],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Undoes one just-logged drink. Only the latest non-deleted drink logged within the undo
/// window can be undone; older dated logs are untouched. The row is removed and a sticky sync
/// tombstone records the deletion, so other computers drop it and never see it again.
pub fn undo(conn: &mut Connection, now: i64, drink_id: &str) -> CmdResult<()> {
    let tx = conn.transaction()?;
    let undone = tx
        .query_row(
            "SELECT 1 FROM water_deleted WHERE id = ?1",
            [drink_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if undone {
        return Ok(());
    }
    let row: Option<(i64, String)> = tx
        .query_row(
            "SELECT at, kind FROM water WHERE id = ?1",
            [drink_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((at, kind)) = row else {
        return Err(CommandError::NotFound(
            "That drink is no longer here.".into(),
        ));
    };
    if kind != "drank" {
        return Err(CommandError::Invalid(
            "Only a logged drink can be undone.".into(),
        ));
    }
    let latest: Option<String> = tx
        .query_row(
            "SELECT id FROM water WHERE kind = 'drank' ORDER BY at DESC, id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    if latest.as_deref() != Some(drink_id) {
        return Err(CommandError::Invalid(
            "Only the latest drink can be undone.".into(),
        ));
    }
    if now - at > UNDO_WINDOW_MS {
        return Err(CommandError::Invalid(
            "That drink is too old to undo.".into(),
        ));
    }
    tx.execute("DELETE FROM water WHERE id = ?1", [drink_id])?;
    tx.execute("INSERT INTO water_deleted (id) VALUES (?1)", [drink_id])?;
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
    let break_card = match current_break {
        Some(b) if s.enabled => open_break_nudge(conn, b)?,
        _ => None,
    };
    let nudge = match break_card {
        Some(n) => Some(n),
        None if s.timed_min.is_some() => open_timed_nudge(conn)?,
        None => None,
    };
    let next_reminder_at = match s.timed_min {
        Some(min) => {
            let since = meta(conn, "water_timed_since")?.and_then(|v| v.parse::<i64>().ok());
            let anchor = match (last_event_at(conn)?, since) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            anchor.map(|a| a + min * 60_000)
        }
        None => None,
    };
    let last_drink_id: Option<String> = conn
        .query_row(
            "SELECT id FROM water WHERE kind = 'drank' ORDER BY at DESC, id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(WaterView {
        enabled: s.enabled,
        interval_min: s.interval_min,
        target: s.target,
        drinks_today,
        nudge,
        timed_min: s.timed_min,
        next_reminder_at,
        last_drink_id,
    })
}
