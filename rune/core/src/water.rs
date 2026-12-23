//! Optional water reminders and drink logging (PRD D10, P8, US-118; TRD §3.3; NAU-363).
//! Drinks are logged, never total water. There is no default target. Break reminders are on
//! by default, at most once per interval since the last nudge or drink, and missed ones never
//! queue. Optional timed reminders fire on the clock, independently of the Pomodoro, never
//! stack, and stop when turned off. Both can be limited to work hours. Nothing here touches
//! the timer phase.
//!
//! A drink carries the amount of the serving it was logged with. Drinks logged before amounts
//! existed keep a NULL amount: they still count as drinks and are never given a guessed volume.
use chrono::{Local, LocalResult, NaiveDate, TimeZone, Timelike};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{CmdResult, CommandError};

pub const INTERVALS_MIN: [i64; 3] = [60, 90, 120];
pub const DEFAULT_INTERVAL_MIN: i64 = 60;
pub const TIMED_INTERVALS_MIN: [i64; 3] = [30, 60, 90];
pub const TARGET_MAX: i64 = 12;
/// Only a just-logged drink can be undone, and only a just-removed one restored.
pub const UNDO_WINDOW_MS: i64 = 5 * 60_000;
/// A serving or a logged amount, in millilitres.
pub const AMOUNT_ML_MIN: i64 = 10;
pub const AMOUNT_ML_MAX: i64 = 3000;
/// A personal amount target, in millilitres.
pub const TARGET_ML_MIN: i64 = 250;
pub const TARGET_ML_MAX: i64 = 10_000;
pub const SERVING_NAME_MAX: usize = 60;
pub const SERVINGS_MAX: usize = 12;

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

/// One editable preset: what a chip, the header drop or a "Drank" answer logs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Serving {
    pub id: String,
    pub name: String,
    pub ml: i64,
}

/// The starting presets for a profile that never saved its own. They are a starting point to
/// edit, not advice; there is still no default target.
pub fn default_servings() -> Vec<Serving> {
    [
        ("glass", "Glass", 250),
        ("mug", "Mug", 350),
        ("bottle", "Bottle", 500),
    ]
    .into_iter()
    .map(|(id, name, ml)| Serving {
        id: id.into(),
        name: name.into(),
        ml,
    })
    .collect()
}

/// What a drink logged from the header, a chip or the amount picker is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrinkInput {
    /// Log this saved serving.
    pub serving_id: Option<String>,
    /// Log this amount instead (the amount picker or Other amount).
    pub ml: Option<i64>,
    /// Optional label for an amount logged without a serving.
    pub name: Option<String>,
}

/// One of today's drinks. `ml` is None for a drink logged before amounts existed.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DrinkView {
    pub id: String,
    pub at: i64,
    pub ml: Option<i64>,
    pub name: Option<String>,
}

fn check_amount(ml: i64) -> CmdResult<i64> {
    if !(AMOUNT_ML_MIN..=AMOUNT_ML_MAX).contains(&ml) {
        return Err(CommandError::Invalid(format!(
            "An amount is {AMOUNT_ML_MIN} to {AMOUNT_ML_MAX} ml."
        )));
    }
    Ok(ml)
}

fn clean_name(name: &str) -> CmdResult<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(CommandError::Invalid("Give the serving a name.".into()));
    }
    if n.chars().count() > SERVING_NAME_MAX {
        return Err(CommandError::Invalid(format!(
            "A serving name is at most {SERVING_NAME_MAX} characters."
        )));
    }
    Ok(n.to_string())
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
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
    /// Millilitres logged today, from drinks whose amount is known.
    pub ml_today: i64,
    /// Today's drinks with no recorded amount (logged before amounts existed).
    pub unknown_today: i64,
    /// A personal amount target in ml; exclusive with `target` (drinks).
    pub target_ml: Option<i64>,
    /// Work hours as minutes after local midnight; reminders only fire inside them.
    pub hours_from: Option<i64>,
    pub hours_to: Option<i64>,
    /// While break reminders are on: the earliest moment a break brings a reminder (the last
    /// drink or nudge plus the interval, moved into work hours). At or before now, the next
    /// break brings one; None when nothing was logged or nudged yet.
    pub next_break_after: Option<i64>,
    pub servings: Vec<Serving>,
    /// The serving the header drop and a "Drank" answer log.
    pub default_serving_id: String,
    /// Today's drinks, newest first.
    pub drinks: Vec<DrinkView>,
}

fn meta(conn: &Connection, key: &str) -> CmdResult<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

fn put_meta(conn: &Connection, key: &str, value: &str) -> CmdResult<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// The profile's servings and the one the header logs. A profile that never saved its own
/// gets the starting presets; a damaged saved list falls back to them too.
pub fn servings(conn: &Connection) -> CmdResult<(Vec<Serving>, String)> {
    let saved: Option<Vec<Serving>> = meta(conn, "water_servings")?
        .and_then(|v| serde_json::from_str(&v).ok())
        .filter(|list: &Vec<Serving>| {
            !list.is_empty()
                && list.len() <= SERVINGS_MAX
                && list.iter().all(|s| {
                    valid_id(&s.id) && clean_name(&s.name).is_ok() && check_amount(s.ml).is_ok()
                })
        });
    let list = saved.unwrap_or_else(default_servings);
    let default = meta(conn, "water_default_serving")?
        .filter(|id| list.iter().any(|s| &s.id == id))
        .unwrap_or_else(|| list[0].id.clone());
    Ok((list, default))
}

/// Replaces the servings and picks the one the header logs. Drinks already logged keep the
/// amount and name they were logged with.
pub fn save_servings(conn: &mut Connection, list: Vec<Serving>, default_id: &str) -> CmdResult<()> {
    if list.is_empty() {
        return Err(CommandError::Invalid("Keep at least one serving.".into()));
    }
    if list.len() > SERVINGS_MAX {
        return Err(CommandError::Invalid(format!(
            "Keep at most {SERVINGS_MAX} servings."
        )));
    }
    let mut clean = Vec::with_capacity(list.len());
    for s in list {
        if !valid_id(&s.id) || clean.iter().any(|c: &Serving| c.id == s.id) {
            return Err(CommandError::Invalid(
                "A serving id is missing or repeated.".into(),
            ));
        }
        clean.push(Serving {
            name: clean_name(&s.name)?,
            ml: check_amount(s.ml)?,
            id: s.id,
        });
    }
    if !clean.iter().any(|s| s.id == default_id) {
        return Err(CommandError::Invalid(
            "The header has to log one of your servings.".into(),
        ));
    }
    let tx = conn.transaction()?;
    put_meta(&tx, "water_servings", &serde_json::to_string(&clean)?)?;
    put_meta(&tx, "water_default_serving", default_id)?;
    tx.commit()?;
    Ok(())
}

/// The personal amount target in ml, if one is set.
fn target_ml(conn: &Connection) -> CmdResult<Option<i64>> {
    Ok(meta(conn, "water_target_ml")?
        .and_then(|v| v.parse().ok())
        .filter(|v| (TARGET_ML_MIN..=TARGET_ML_MAX).contains(v)))
}

/// Sets the optional personal target: none, a number of drinks, or an amount. Setting one
/// clears the other, so there is never more than one target.
pub fn save_target(conn: &mut Connection, drinks: Option<i64>, ml: Option<i64>) -> CmdResult<()> {
    if drinks.is_some() && ml.is_some() {
        return Err(CommandError::Invalid(
            "Pick a target in drinks or in ml, not both.".into(),
        ));
    }
    if let Some(t) = drinks {
        if !(1..=TARGET_MAX).contains(&t) {
            return Err(CommandError::Invalid(format!(
                "A personal target is 1 to {TARGET_MAX} drinks, or none."
            )));
        }
    }
    if let Some(t) = ml {
        if !(TARGET_ML_MIN..=TARGET_ML_MAX).contains(&t) {
            return Err(CommandError::Invalid(format!(
                "An amount target is {TARGET_ML_MIN} to {TARGET_ML_MAX} ml, or none."
            )));
        }
    }
    let tx = conn.transaction()?;
    match drinks {
        Some(t) => put_meta(&tx, "water_target", &t.to_string())?,
        None => {
            tx.execute("DELETE FROM meta WHERE key = 'water_target'", [])?;
        }
    }
    match ml {
        Some(t) => put_meta(&tx, "water_target_ml", &t.to_string())?,
        None => {
            tx.execute("DELETE FROM meta WHERE key = 'water_target_ml'", [])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Work hours as minutes after local midnight, `from < to`, or None for any time.
pub fn hours(conn: &Connection) -> CmdResult<Option<(i64, i64)>> {
    Ok(meta(conn, "water_hours")?.and_then(|v| {
        let (a, b) = v.split_once('-')?;
        let (a, b) = (a.parse::<i64>().ok()?, b.parse::<i64>().ok()?);
        (0 <= a && a < b && b <= 1440).then_some((a, b))
    }))
}

/// Limits reminders to work hours (minutes after local midnight), or lifts the limit.
pub fn save_hours(conn: &mut Connection, hours: Option<(i64, i64)>) -> CmdResult<()> {
    match hours {
        Some((from, to)) => {
            if !(0..1440).contains(&from) || !(1..=1440).contains(&to) {
                return Err(CommandError::Invalid("Work hours are times of day.".into()));
            }
            if from >= to {
                return Err(CommandError::Invalid(
                    "Work hours must end after they start.".into(),
                ));
            }
            put_meta(conn, "water_hours", &format!("{from}-{to}"))?;
        }
        None => {
            conn.execute("DELETE FROM meta WHERE key = 'water_hours'", [])?;
        }
    }
    Ok(())
}

/// Local wall clock: a civil day plus minutes after local midnight within that day.
type LocalMinute = (NaiveDate, i64);

/// Converts between epoch instants and local wall time, so work hours are resolved on the
/// local calendar instead of by adding wall minutes to midnight.
trait Zone {
    fn local_minute(&self, ms: i64) -> Option<LocalMinute>;
    fn at_minute(&self, day: NaiveDate, minute: i64) -> LocalResult<i64>;
}

struct LocalZone;

impl Zone for LocalZone {
    fn local_minute(&self, ms: i64) -> Option<LocalMinute> {
        match Local.timestamp_millis_opt(ms) {
            LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => Some((
                t.date_naive(),
                i64::from(t.hour()) * 60 + i64::from(t.minute()),
            )),
            LocalResult::None => None,
        }
    }

    fn at_minute(&self, day: NaiveDate, minute: i64) -> LocalResult<i64> {
        let Some(naive) = day.and_hms_opt((minute / 60) as u32, (minute % 60) as u32, 0) else {
            return LocalResult::None;
        };
        match Local.from_local_datetime(&naive) {
            LocalResult::Single(t) => LocalResult::Single(t.timestamp_millis()),
            LocalResult::Ambiguous(a, b) => {
                LocalResult::Ambiguous(a.timestamp_millis(), b.timestamp_millis())
            }
            LocalResult::None => LocalResult::None,
        }
    }
}

/// The first instant after `after` at or past local wall time `minute` on `day`. A wall time a
/// DST change skips moves on to the first valid local minute; a repeated wall time keeps its
/// earliest occurrence after `after`.
fn first_local_instant<Z: Zone>(zone: &Z, day: NaiveDate, minute: i64, after: i64) -> Option<i64> {
    let mut day = day;
    let mut minute = minute;
    for _ in 0..(24 * 60) {
        if minute >= 24 * 60 {
            day = day.succ_opt()?;
            minute -= 24 * 60;
        }
        match zone.at_minute(day, minute) {
            LocalResult::Single(t) if t > after => return Some(t),
            LocalResult::Ambiguous(a, b) => {
                if a > after {
                    return Some(a);
                }
                if b > after {
                    return Some(b);
                }
            }
            _ => {}
        }
        minute += 1;
    }
    None
}

fn in_hours_in<Z: Zone>(zone: &Z, window: Option<(i64, i64)>, now: i64) -> bool {
    match (window, zone.local_minute(now)) {
        (Some((from, to)), Some((_, m))) => from <= m && m < to,
        _ => true,
    }
}

fn in_hours(window: Option<(i64, i64)>, now: i64) -> bool {
    in_hours_in(&LocalZone, window, now)
}

/// The first moment at or after `at` that lies inside work hours.
fn into_hours_in<Z: Zone>(zone: &Z, window: Option<(i64, i64)>, at: i64) -> i64 {
    let Some((from, to)) = window else {
        return at;
    };
    let Some((day, m)) = zone.local_minute(at) else {
        return at;
    };
    if m < from {
        first_local_instant(zone, day, from, at).unwrap_or(at)
    } else if m >= to {
        let Some(next) = day.succ_opt() else {
            return at;
        };
        first_local_instant(zone, next, from, at).unwrap_or(at)
    } else {
        at
    }
}

/// When a reminder due at `due` can actually come: as is inside work hours, or the next start
/// of work hours. One already overdue while work hours are over comes at the next start.
fn next_in_hours_in<Z: Zone>(zone: &Z, window: Option<(i64, i64)>, due: i64, now: i64) -> i64 {
    if due <= now && !in_hours_in(zone, window, now) {
        into_hours_in(zone, window, now)
    } else {
        into_hours_in(zone, window, due)
    }
}

fn next_in_hours(window: Option<(i64, i64)>, due: i64, now: i64) -> i64 {
    next_in_hours_in(&LocalZone, window, due, now)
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
            tx.execute("DELETE FROM meta WHERE key = 'water_target_ml'", [])?;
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
    if !s.enabled || !in_hours(hours(tx)?, now) {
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
/// the id of the card it recorded, if any. Never touches the timer phase.
pub fn tick_timed(
    conn: &mut Connection,
    current_break: Option<&str>,
    now: i64,
) -> CmdResult<Option<String>> {
    let s = settings(conn)?;
    let Some(min) = s.timed_min else {
        return Ok(None);
    };
    if !in_hours(hours(conn)?, now) {
        return Ok(None);
    }
    if open_timed_nudge(conn)?.is_some() {
        return Ok(None);
    }
    if let Some(b) = current_break {
        if open_break_nudge(conn, b)?.is_some() {
            return Ok(None);
        }
    }
    let since = meta(conn, "water_timed_since")?.and_then(|v| v.parse::<i64>().ok());
    let anchor = match (last_event_at(conn)?, since) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    let Some(anchor) = anchor else {
        return Ok(None);
    };
    if now - anchor < min * 60_000 {
        return Ok(None);
    }
    let id = Uuid::now_v7().to_string();
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO water (id, at, kind, break_id) VALUES (?1, ?2, 'nudge', NULL)",
        params![id, now],
    )?;
    tx.commit()?;
    Ok(Some(id))
}

/// The amount and label a drink is logged with: an explicit amount, a named serving, or the
/// serving the header logs.
fn amount_of(conn: &Connection, drink: &DrinkInput) -> CmdResult<(i64, Option<String>)> {
    if let Some(ml) = drink.ml {
        let name = match drink.name.as_deref().map(str::trim) {
            Some(n) if !n.is_empty() => Some(clean_name(n)?),
            _ => None,
        };
        return Ok((check_amount(ml)?, name));
    }
    let (list, default) = servings(conn)?;
    let id = drink.serving_id.as_deref().unwrap_or(&default);
    let s = list
        .into_iter()
        .find(|s| s.id == id)
        .ok_or_else(|| CommandError::NotFound("That serving is no longer here.".into()))?;
    Ok((s.ml, Some(s.name)))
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
    drink: &DrinkInput,
) -> CmdResult<()> {
    let (ml, name) = if kind == WaterKind::Drank {
        let (ml, name) = amount_of(conn, drink)?;
        (Some(ml), name)
    } else {
        (None, None)
    };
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
                    let id = Uuid::now_v7().to_string();
                    tx.execute(
                        "INSERT INTO water (id, at, kind, ml, name) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![id, now, kind.as_str(), ml, name],
                    )?;
                    if kind == WaterKind::Drank {
                        put_meta(&tx, "water_last_logged", &id)?;
                    }
                }
            }
        }
        None => {
            if kind != WaterKind::Drank {
                return Err(CommandError::Invalid(
                    "Skip answers a water reminder.".into(),
                ));
            }
            let id = Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO water (id, at, kind, ml, name) VALUES (?1, ?2, 'drank', ?3, ?4)",
                params![id, now, ml, name],
            )?;
            put_meta(&tx, "water_last_logged", &id)?;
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

/// The drink Undo may take back: the one this computer logged last, while it still exists.
/// A drink synced in from another computer, even one dated later, never takes its place.
/// Without one (a profile from before this was recorded, or after that drink was undone), the
/// latest drink by time.
fn undoable_drink(conn: &Connection) -> CmdResult<Option<String>> {
    if let Some(id) = meta(conn, "water_last_logged")? {
        let exists = conn
            .query_row(
                "SELECT 1 FROM water WHERE id = ?1 AND kind = 'drank'",
                [&id],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if exists {
            return Ok(Some(id));
        }
    }
    Ok(conn
        .query_row(
            "SELECT id FROM water WHERE kind = 'drank' ORDER BY at DESC, id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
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
    let latest = undoable_drink(&tx)?;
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

/// Removes one logged drink (a correction from the Water tab). The row's amount and time are
/// kept aside locally so Undo can put it back; a sticky sync tombstone removes it everywhere.
pub fn remove(conn: &mut Connection, now: i64, drink_id: &str) -> CmdResult<()> {
    let tx = conn.transaction()?;
    let row: Option<(i64, Option<i64>, Option<String>)> = tx
        .query_row(
            "SELECT at, ml, name FROM water WHERE id = ?1 AND kind = 'drank'",
            [drink_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((at, ml, name)) = row else {
        return Err(CommandError::NotFound(
            "That drink is no longer here.".into(),
        ));
    };
    tx.execute(
        "INSERT OR REPLACE INTO water_removed (id, at, ml, name, removed_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![drink_id, at, ml, name, now],
    )?;
    tx.execute("DELETE FROM water WHERE id = ?1", [drink_id])?;
    tx.execute(
        "INSERT OR IGNORE INTO water_deleted (id) VALUES (?1)",
        [drink_id],
    )?;
    tx.commit()?;
    Ok(())
}

/// Undoes a removal made moments ago: the drink comes back at its original time with its
/// original amount (or still none). Its old id stays tombstoned, so it returns under a new one.
pub fn restore(conn: &mut Connection, now: i64, drink_id: &str) -> CmdResult<()> {
    let tx = conn.transaction()?;
    let row: Option<(i64, Option<i64>, Option<String>, i64)> = tx
        .query_row(
            "SELECT at, ml, name, removed_at FROM water_removed WHERE id = ?1",
            [drink_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((at, ml, name, removed_at)) = row else {
        return Err(CommandError::NotFound(
            "That drink can't be brought back.".into(),
        ));
    };
    if now - removed_at > UNDO_WINDOW_MS {
        return Err(CommandError::Invalid(
            "That removal is too old to undo.".into(),
        ));
    }
    tx.execute(
        "INSERT INTO water (id, at, kind, ml, name) VALUES (?1, ?2, 'drank', ?3, ?4)",
        params![Uuid::now_v7().to_string(), at, ml, name],
    )?;
    tx.execute("DELETE FROM water_removed WHERE id = ?1", [drink_id])?;
    tx.commit()?;
    Ok(())
}

pub fn view(
    conn: &Connection,
    now: i64,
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
    let window = hours(conn)?;
    let next_reminder_at = match s.timed_min {
        Some(min) => {
            let since = meta(conn, "water_timed_since")?.and_then(|v| v.parse::<i64>().ok());
            let anchor = match (last_event_at(conn)?, since) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            anchor.map(|a| next_in_hours(window, a + min * 60_000, now))
        }
        None => None,
    };
    let next_break_after = if s.enabled {
        last_event_at(conn)?
            .map(|a| a + s.interval_min * 60_000)
            .map(|at| next_in_hours(window, at, now))
    } else {
        None
    };
    let mut stmt = conn.prepare(
        "SELECT id, at, ml, name FROM water WHERE kind = 'drank' AND at >= ?1 AND at < ?2
         ORDER BY at DESC, id DESC",
    )?;
    let drinks: Vec<DrinkView> = stmt
        .query_map(params![day.0, day.1], |r| {
            Ok(DrinkView {
                id: r.get(0)?,
                at: r.get(1)?,
                ml: r.get(2)?,
                name: r.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let ml_today = drinks.iter().filter_map(|d| d.ml).sum();
    let unknown_today = drinks.iter().filter(|d| d.ml.is_none()).count() as i64;
    let (servings, default_serving_id) = servings(conn)?;
    let target_ml = if s.target.is_some() {
        None
    } else {
        target_ml(conn)?
    };
    let last_drink_id = undoable_drink(conn)?;
    Ok(WaterView {
        enabled: s.enabled,
        interval_min: s.interval_min,
        target: s.target,
        drinks_today,
        nudge,
        timed_min: s.timed_min,
        next_reminder_at,
        last_drink_id,
        ml_today,
        unknown_today,
        target_ml,
        hours_from: window.map(|w| w.0),
        hours_to: window.map(|w| w.1),
        next_break_after,
        servings,
        default_serving_id,
        drinks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    /// US Eastern in 2026: clocks jump forward on 2026-03-08 02:00 EST and fall back on
    /// 2026-11-01 02:00 EDT.
    struct Eastern2026 {
        standard_ms: i64,
        daylight_ms: i64,
        spring_utc: i64,
        fall_utc: i64,
    }

    impl Eastern2026 {
        fn new() -> Self {
            Self {
                standard_ms: -5 * 60 * 60_000,
                daylight_ms: -4 * 60 * 60_000,
                spring_utc: 1_772_953_200_000,
                fall_utc: 1_793_512_800_000,
            }
        }

        fn offset(&self, ms: i64) -> i64 {
            if (self.spring_utc..self.fall_utc).contains(&ms) {
                self.daylight_ms
            } else {
                self.standard_ms
            }
        }
    }

    impl Zone for Eastern2026 {
        fn local_minute(&self, ms: i64) -> Option<LocalMinute> {
            let t = Utc.timestamp_millis_opt(ms + self.offset(ms)).single()?;
            Some((
                t.date_naive(),
                i64::from(t.hour()) * 60 + i64::from(t.minute()),
            ))
        }

        fn at_minute(&self, day: NaiveDate, minute: i64) -> LocalResult<i64> {
            let Some(naive) = day.and_hms_opt((minute / 60) as u32, (minute % 60) as u32, 0) else {
                return LocalResult::None;
            };
            let utc = Utc.from_utc_datetime(&naive).timestamp_millis();
            let mut valid: Vec<i64> = [self.standard_ms, self.daylight_ms]
                .into_iter()
                .map(|offset| utc - offset)
                .filter(|&candidate| self.offset(candidate) == utc - candidate)
                .collect();
            valid.sort_unstable();
            match valid.as_slice() {
                [] => LocalResult::None,
                [t] => LocalResult::Single(*t),
                [a, b, ..] => LocalResult::Ambiguous(*a, *b),
            }
        }
    }

    const WORK_HOURS: Option<(i64, i64)> = Some((9 * 60, 17 * 60));

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn after_hours_preview_lands_on_local_nine_across_spring_forward() {
        let z = Eastern2026::new();
        let now = 1_772_938_800_000; // 2026-03-07 22:00 EST
        let due = now + 30 * 60_000;
        let next = next_in_hours_in(&z, WORK_HOURS, due, now);
        assert_eq!(next, 1_772_974_800_000); // 2026-03-08 09:00 EDT
        assert_eq!(next - now, 600 * 60_000);
        assert_eq!(z.local_minute(next), Some((date(2026, 3, 8), 9 * 60)));
    }

    #[test]
    fn after_hours_preview_lands_on_local_nine_across_fall_back() {
        let z = Eastern2026::new();
        let now = 1_793_498_400_000; // 2026-10-31 22:00 EDT
        let due = now + 30 * 60_000;
        let next = next_in_hours_in(&z, WORK_HOURS, due, now);
        assert_eq!(next, 1_793_541_600_000); // 2026-11-01 09:00 EST
        assert_eq!(next - now, 720 * 60_000);
        assert_eq!(z.local_minute(next), Some((date(2026, 11, 1), 9 * 60)));
    }

    #[test]
    fn after_hours_preview_stays_on_local_nine_on_an_ordinary_day() {
        let z = Eastern2026::new();
        let now = 1_797_303_600_000; // 2026-12-14 22:00 EST
        let due = now + 30 * 60_000;
        let next = next_in_hours_in(&z, WORK_HOURS, due, now);
        assert_eq!(next, 1_797_343_200_000); // 2026-12-15 09:00 EST
        assert_eq!(next - now, 660 * 60_000);
        assert_eq!(z.local_minute(next), Some((date(2026, 12, 15), 9 * 60)));
    }

    #[test]
    fn a_work_start_skipped_by_a_dst_gap_lands_at_the_first_valid_moment() {
        let z = Eastern2026::new();
        let at = 1_772_949_600_000; // 2026-03-08 01:00 EST, before 02:30
        let next = into_hours_in(&z, Some((2 * 60 + 30, 5 * 60)), at);
        assert_eq!(next, 1_772_953_200_000); // 03:00 EDT, the first valid local moment
        assert_eq!(z.local_minute(next), Some((date(2026, 3, 8), 3 * 60)));
        assert!(in_hours_in(&z, Some((2 * 60 + 30, 5 * 60)), next));
    }

    #[test]
    fn an_ambiguous_work_start_uses_the_first_occurrence_after_now() {
        let z = Eastern2026::new();
        let window = Some((60 + 30, 5 * 60));
        let before = 1_793_507_400_000; // 2026-11-01 00:30 EDT
        assert_eq!(
            into_hours_in(&z, window, before),
            1_793_511_000_000, // 01:30 EDT, the first occurrence
        );
        let repeated = 1_793_513_700_000; // 2026-11-01 01:15 EST, after 01:30 EDT
        assert_eq!(
            into_hours_in(&z, window, repeated),
            1_793_514_600_000, // 01:30 EST, the next occurrence
        );
        assert_eq!(
            z.local_minute(1_793_514_600_000),
            Some((date(2026, 11, 1), 60 + 30))
        );
    }
}
