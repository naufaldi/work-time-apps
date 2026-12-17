//! Local side of sync (TRD §6.3): change capture, hybrid logical clocks, the outbox, and
//! applying pulled records. Change capture runs in SQLite triggers, so every local edit queues
//! its sync work in the same transaction as the edit itself.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::engine::{validate_category, validate_estimate, validate_title};

/// Migration 2. Additive: sync bookkeeping tables plus triggers on the synced tables.
/// Triggers are muted while pulled records are applied (`sync_state.applying`).
pub const SCHEMA: &str = r#"
CREATE TABLE sync_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  applying INTEGER NOT NULL DEFAULT 0,
  hlc TEXT NOT NULL DEFAULT '',
  cursor INTEGER NOT NULL DEFAULT 0,
  account_id TEXT
);
INSERT INTO sync_state (id) VALUES (1);
CREATE TABLE sync_dirty (
  kind TEXT NOT NULL,
  record_id TEXT NOT NULL,
  field TEXT NOT NULL,
  changed_at INTEGER NOT NULL,
  PRIMARY KEY (kind, record_id, field)
);
CREATE TABLE sync_clock (
  kind TEXT NOT NULL,
  record_id TEXT NOT NULL,
  field TEXT NOT NULL,
  hlc TEXT NOT NULL,
  PRIMARY KEY (kind, record_id, field)
);
CREATE TABLE sync_outbox (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  op_id TEXT NOT NULL UNIQUE,
  account_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  record_id TEXT NOT NULL,
  body TEXT NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0
);

CREATE TRIGGER sync_task_insert AFTER INSERT ON tasks
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty (kind, record_id, field, changed_at)
  SELECT 'task', new.id, f.value, CAST(unixepoch('subsec') * 1000 AS INTEGER)
  FROM json_each('["title","estimate","done_at","deleted","created_at"]') f;
END;
CREATE TRIGGER sync_task_title AFTER UPDATE OF title ON tasks
WHEN old.title IS NOT new.title AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('task', new.id, 'title', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_task_estimate AFTER UPDATE OF estimate ON tasks
WHEN old.estimate IS NOT new.estimate AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('task', new.id, 'estimate', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_task_done AFTER UPDATE OF done_at ON tasks
WHEN old.done_at IS NOT new.done_at AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('task', new.id, 'done_at', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_task_deleted AFTER UPDATE OF deleted ON tasks
WHEN old.deleted IS NOT new.deleted AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('task', new.id, 'deleted', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;

CREATE TRIGGER sync_session_insert AFTER INSERT ON sessions
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_session_update AFTER UPDATE ON sessions
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_segment_insert AFTER INSERT ON segments
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_segment_update AFTER UPDATE ON segments
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_gap_insert AFTER INSERT ON gaps
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT OR REPLACE INTO sync_dirty
    SELECT 'session', new.session_id, 'extra_min', CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE new.extra_min != 0;
END;
CREATE TRIGGER sync_gap_bounds AFTER UPDATE OF start, end ON gaps
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_gap_extra AFTER UPDATE OF extra_min ON gaps
WHEN old.extra_min IS NOT new.extra_min AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'extra_min', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;

CREATE TRIGGER sync_break_insert AFTER INSERT ON breaks
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('break', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_break_update AFTER UPDATE ON breaks
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('break', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
INSERT INTO sync_dirty (kind, record_id, field, changed_at)
  SELECT 'task', t.id, f.value, t.created_at
  FROM tasks t, json_each('["title","estimate","done_at","deleted","created_at"]') f;
INSERT INTO sync_dirty (kind, record_id, field, changed_at)
  SELECT 'session', id, 'core', COALESCE(ended_at, started_at) FROM sessions WHERE outcome != 'running';
INSERT INTO sync_dirty (kind, record_id, field, changed_at)
  SELECT 'session', g.session_id, 'extra_min', COALESCE(g.end, g.start)
  FROM gaps g JOIN sessions s ON s.id = g.session_id WHERE s.outcome != 'running' AND g.extra_min > 0;
INSERT INTO sync_dirty (kind, record_id, field, changed_at)
  SELECT 'break', id, 'core', ended_at FROM breaks WHERE ended_at IS NOT NULL;
"#;

/// Migration 4. Water logs sync (TRD §6.3): each drink or skip is one immutable record. The
/// "Water?" nudge itself stays on its computer, like the break it belongs to. Logs saved
/// before this migration are queued once.
pub const WATER_SCHEMA: &str = r#"
CREATE TRIGGER sync_water_insert AFTER INSERT ON water
WHEN new.kind IN ('drank', 'skip') AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('water', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
INSERT OR REPLACE INTO sync_dirty (kind, record_id, field, changed_at)
  SELECT 'water', id, 'core', at FROM water WHERE kind IN ('drank', 'skip');
"#;

/// Migration 5. History edits become versioned fields (P17): `link` is the to-do a finished
/// session belongs to, `category` its tag. Change capture stops treating them as part of the
/// append-only `core` snapshot, so a category edit on one computer and a link edit on another
/// no longer overwrite each other. Records without the new fields keep applying as before.
pub const EDIT_SCHEMA: &str = r#"
DROP TRIGGER IF EXISTS sync_session_insert;
DROP TRIGGER IF EXISTS sync_session_update;
DROP TRIGGER IF EXISTS sync_segment_insert;
DROP TRIGGER IF EXISTS sync_segment_update;
DROP TRIGGER IF EXISTS sync_session_core;
DROP TRIGGER IF EXISTS sync_session_category;
DROP TRIGGER IF EXISTS sync_segment_core;
DROP TRIGGER IF EXISTS sync_segment_link;

CREATE TRIGGER sync_session_insert AFTER INSERT ON sessions
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'category', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_session_core AFTER UPDATE OF device_id, started_at, ended_at, outcome, credited_at, credit_day ON sessions
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'link', CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'category', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_session_category AFTER UPDATE OF category ON sessions
WHEN old.category IS NOT new.category AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.id, 'category', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_segment_insert AFTER INSERT ON segments
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'link', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_segment_core AFTER UPDATE OF start, end ON segments
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER sync_segment_link AFTER UPDATE OF task_id ON segments
WHEN old.task_id IS NOT new.task_id AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('session', new.session_id, 'link', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
"#;

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum StoreError {
    #[error("storage error: {0}")]
    Storage(String),
    #[error("This computer's copy belongs to another account, so it was not synced.")]
    WrongAccount,
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Storage(e.to_string())
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        StoreError::Storage(e.to_string())
    }
}

pub type StoreResult<T> = Result<T, StoreError>;

/// A hybrid logical clock value: wall ms, a counter, and the device id as a tie-break.
/// Its string form sorts in clock order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hlc {
    pub ms: i64,
    pub counter: u16,
    pub device: String,
}

impl Hlc {
    pub fn encode(&self) -> String {
        format!("{:013}-{:04x}-{}", self.ms, self.counter, self.device)
    }

    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.splitn(3, '-');
        let ms = parts.next()?;
        let counter = parts.next()?;
        let device = parts.next()?;
        if ms.len() != 13 || counter.len() != 4 || device.is_empty() || device.len() > 64 {
            return None;
        }
        Some(Self {
            ms: ms.parse().ok()?,
            counter: u16::from_str_radix(counter, 16).ok()?,
            device: device.to_string(),
        })
    }

    /// The next local clock value at or after `wall`, strictly after `last`.
    pub fn next(last: Option<&Hlc>, wall: i64, device: &str) -> Hlc {
        match last {
            Some(l) if l.ms >= wall => {
                if l.counter == u16::MAX {
                    Hlc {
                        ms: l.ms + 1,
                        counter: 0,
                        device: device.into(),
                    }
                } else {
                    Hlc {
                        ms: l.ms,
                        counter: l.counter + 1,
                        device: device.into(),
                    }
                }
            }
            _ => Hlc {
                ms: wall,
                counter: 0,
                device: device.into(),
            },
        }
    }
}

/// One field value with the clock of the edit that set it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldValue {
    pub v: Value,
    pub hlc: String,
}

/// One change to upload: the dirty fields of one record, with a globally unique operation id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Op {
    pub op_id: String,
    pub kind: String,
    pub id: String,
    pub fields: BTreeMap<String, FieldValue>,
}

/// A record as the service holds it: every field with its winning clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub seq: i64,
    pub kind: String,
    pub id: String,
    pub fields: BTreeMap<String, FieldValue>,
}

/// Opens a profile database for sync work. Foreign keys stay off on this connection, so a
/// session that arrives before its task still applies; the task joins up when it arrives.
pub fn open(path: &Path) -> StoreResult<Connection> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    crate::db::migrate(&mut conn)?;
    conn.pragma_update(None, "foreign_keys", "OFF")?;
    Ok(conn)
}

fn device_id(tx: &Transaction<'_>) -> StoreResult<String> {
    Ok(
        tx.query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
            r.get(0)
        })?,
    )
}

fn last_hlc(tx: &Transaction<'_>) -> StoreResult<Option<Hlc>> {
    let s: String = tx.query_row("SELECT hlc FROM sync_state WHERE id = 1", [], |r| r.get(0))?;
    Ok(Hlc::parse(&s))
}

fn set_hlc(tx: &Transaction<'_>, h: &Hlc) -> StoreResult<()> {
    tx.execute("UPDATE sync_state SET hlc = ?1 WHERE id = 1", [h.encode()])?;
    Ok(())
}

/// Binds the profile to one account the first time it syncs, and refuses any other account
/// afterwards, so queued work can never upload under someone else's sign-in.
fn claim_account(tx: &Transaction<'_>, account_id: &str) -> StoreResult<()> {
    let owner: Option<String> =
        tx.query_row("SELECT account_id FROM sync_state WHERE id = 1", [], |r| {
            r.get(0)
        })?;
    match owner {
        Some(o) if o != account_id => Err(StoreError::WrongAccount),
        Some(_) => Ok(()),
        None => {
            tx.execute(
                "UPDATE sync_state SET account_id = ?1 WHERE id = 1",
                [account_id],
            )?;
            Ok(())
        }
    }
}

fn read_task_field(tx: &Transaction<'_>, id: &str, field: &str) -> StoreResult<Option<Value>> {
    type Row = (String, Option<i64>, Option<i64>, i64, i64, Option<i64>);
    let row: Option<Row> = tx
        .query_row(
            "SELECT title, estimate, done_at, deleted, created_at, archived_at FROM tasks WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let Some((title, estimate, done_at, deleted, created_at, archived_at)) = row else {
        return Ok(None);
    };
    Ok(match field {
        "title" => Some(json!(title)),
        "estimate" => Some(json!(estimate)),
        "done_at" => Some(json!(done_at)),
        "deleted" => Some(json!(deleted != 0)),
        "created_at" => Some(json!(created_at)),
        "archived_at" => Some(json!(archived_at)),
        _ => None,
    })
}

/// A finished session as one snapshot: the row, its counted segments and its gap.
/// Running sessions return `None`: a live timer never leaves the device (P14).
fn read_session_core(tx: &Transaction<'_>, id: &str) -> StoreResult<Option<Value>> {
    type Row = (
        String,
        String,
        i64,
        Option<i64>,
        String,
        Option<i64>,
        Option<String>,
    );
    let row: Option<Row> = tx
        .query_row(
            "SELECT device_id, category, started_at, ended_at, outcome, credited_at, credit_day FROM sessions WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .optional()?;
    let Some((device_id, category, started_at, ended_at, outcome, credited_at, credit_day)) = row
    else {
        return Ok(None);
    };
    if outcome == "running" {
        return Ok(None);
    }
    let mut stmt = tx.prepare(
        "SELECT task_id, start, end FROM segments WHERE session_id = ?1 ORDER BY start, id",
    )?;
    let segments = stmt
        .query_map([id], |r| {
            Ok(json!({ "taskId": r.get::<_, Option<String>>(0)?, "start": r.get::<_, i64>(1)?, "end": r.get::<_, i64>(2)? }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let gap: Option<Value> = tx
        .query_row(
            "SELECT id, start, end FROM gaps WHERE session_id = ?1",
            [id],
            |r| {
                Ok(json!({ "id": r.get::<_, String>(0)?, "start": r.get::<_, i64>(1)?, "end": r.get::<_, Option<i64>>(2)? }))
            },
        )
        .optional()?;
    Ok(Some(json!({
        "deviceId": device_id,
        "category": category,
        "startedAt": started_at,
        "endedAt": ended_at,
        "outcome": outcome,
        "creditedAt": credited_at,
        "creditDay": credit_day,
        "segments": segments,
        "gap": gap,
    })))
}

fn read_session_extra(tx: &Transaction<'_>, id: &str) -> StoreResult<Option<Value>> {
    let finished: bool = tx
        .query_row(
            "SELECT outcome != 'running' FROM sessions WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    if !finished {
        return Ok(None);
    }
    Ok(tx
        .query_row(
            "SELECT extra_min FROM gaps WHERE session_id = ?1",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .map(|m| json!(m)))
}

/// The to-do a finished session belongs to, when every segment agrees (US-120). A session
/// whose segments were split between to-dos mid-focus has no single link: its per-segment
/// attribution stays in `core` and this field is not uploaded.
fn read_session_link(tx: &Transaction<'_>, id: &str) -> StoreResult<Option<Value>> {
    let finished: bool = tx
        .query_row(
            "SELECT outcome != 'running' FROM sessions WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    if !finished {
        return Ok(None);
    }
    let mut stmt =
        tx.prepare("SELECT task_id FROM segments WHERE session_id = ?1 ORDER BY start, id")?;
    let ids: Vec<Option<String>> = stmt
        .query_map([id], |r| r.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let Some(first) = ids.first() else {
        return Ok(None);
    };
    Ok(ids.iter().all(|t| t == first).then(|| json!(first)))
}

fn read_session_category(tx: &Transaction<'_>, id: &str) -> StoreResult<Option<Value>> {
    Ok(tx
        .query_row(
            "SELECT category FROM sessions WHERE id = ?1 AND outcome != 'running'",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(|c| json!(c)))
}

/// Only an ended break syncs; a running break stays on its device.
fn read_break_core(tx: &Transaction<'_>, id: &str) -> StoreResult<Option<Value>> {
    type Row = (String, Option<String>, i64, i64, Option<i64>);
    let row: Option<Row> = tx
        .query_row(
            "SELECT device_id, after_session_id, started_at, deadline, ended_at FROM breaks WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    Ok(match row {
        Some((device_id, after, started_at, deadline, Some(ended_at))) => Some(json!({
            "deviceId": device_id,
            "afterSessionId": after,
            "startedAt": started_at,
            "deadline": deadline,
            "endedAt": ended_at,
        })),
        _ => None,
    })
}

/// A drink's immutable core. The amount and label ride along only when known, so a drink from
/// before amounts existed uploads exactly as it always did, and older computers ignore them.
fn read_water_core(tx: &Transaction<'_>, id: &str) -> StoreResult<Option<Value>> {
    Ok(tx
        .query_row(
            "SELECT at, kind, ml, name FROM water WHERE id = ?1 AND kind IN ('drank', 'skip')",
            [id],
            |r| {
                let mut v = json!({ "at": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)? });
                if let Some(ml) = r.get::<_, Option<i64>>(2)? {
                    v["ml"] = json!(ml);
                }
                if let Some(name) = r.get::<_, Option<String>>(3)? {
                    v["name"] = json!(name);
                }
                Ok(v)
            },
        )
        .optional()?)
}

/// An undone drink's sticky tombstone, queued as the `deleted` field of its water record.
fn read_water_deleted(tx: &Transaction<'_>, id: &str) -> StoreResult<Option<Value>> {
    let gone = tx
        .query_row(
            "SELECT 1 FROM water_deleted WHERE id = ?1",
            [id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    Ok(gone.then_some(json!(true)))
}

fn read_field(
    tx: &Transaction<'_>,
    kind: &str,
    id: &str,
    field: &str,
) -> StoreResult<Option<Value>> {
    match (kind, field) {
        ("task", f) => read_task_field(tx, id, f),
        ("session", "core") => read_session_core(tx, id),
        ("session", "extra_min") => read_session_extra(tx, id),
        ("session", "link") => read_session_link(tx, id),
        ("session", "category") => read_session_category(tx, id),
        ("break", "core") => read_break_core(tx, id),
        ("water", "core") => read_water_core(tx, id),
        ("water", "deleted") => read_water_deleted(tx, id),
        _ => Ok(None),
    }
}

/// Turns captured local edits into outbox operations, each field stamped with a fresh clock.
/// Edits that can't sync yet (a running session or break) are dropped from the dirty set; the
/// edit that finishes them marks them again. Returns how many operations were queued.
pub fn stamp(conn: &mut Connection, account_id: &str) -> StoreResult<usize> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let count = stamp_tx(&tx, account_id)?;
    tx.commit()?;
    Ok(count)
}

/// Stamps inside the caller's write transaction, so no local edit can land between stamping
/// and whatever the caller does next.
fn stamp_tx(tx: &Transaction<'_>, account_id: &str) -> StoreResult<usize> {
    claim_account(tx, account_id)?;
    let device = device_id(tx)?;
    let dirty: Vec<(String, String, String, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT kind, record_id, field, changed_at FROM sync_dirty ORDER BY changed_at, kind, record_id, field",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let mut last = last_hlc(tx)?;
    let mut ops: BTreeMap<(String, String), BTreeMap<String, FieldValue>> = BTreeMap::new();
    for (kind, id, field, changed_at) in &dirty {
        let Some(v) = read_field(tx, kind, id, field)? else {
            continue;
        };
        let h = Hlc::next(last.as_ref(), *changed_at, &device);
        tx.execute(
            "INSERT OR REPLACE INTO sync_clock (kind, record_id, field, hlc) VALUES (?1, ?2, ?3, ?4)",
            params![kind, id, field, h.encode()],
        )?;
        ops.entry((kind.clone(), id.clone()))
            .or_default()
            .insert(field.clone(), FieldValue { v, hlc: h.encode() });
        last = Some(h);
    }
    if let Some(h) = &last {
        set_hlc(tx, h)?;
    }
    tx.execute("DELETE FROM sync_dirty", [])?;
    let count = ops.len();
    for ((kind, id), fields) in ops {
        let op = Op {
            op_id: Uuid::now_v7().to_string(),
            kind,
            id,
            fields,
        };
        tx.execute(
            "INSERT INTO sync_outbox (op_id, account_id, kind, record_id, body) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![op.op_id, account_id, op.kind, op.id, serde_json::to_string(&op)?],
        )?;
    }
    Ok(count)
}

/// The next operations to upload for this account, oldest first. Rows queued under another
/// account are never returned.
pub fn outbox(conn: &Connection, account_id: &str, limit: usize) -> StoreResult<Vec<Op>> {
    let mut stmt =
        conn.prepare("SELECT body FROM sync_outbox WHERE account_id = ?1 ORDER BY seq LIMIT ?2")?;
    let bodies = stmt
        .query_map(params![account_id, limit as i64], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    bodies
        .iter()
        .map(|b| serde_json::from_str(b).map_err(StoreError::from))
        .collect()
}

pub fn mark_attempt(conn: &Connection, op_ids: &[String]) -> StoreResult<()> {
    for id in op_ids {
        conn.execute(
            "UPDATE sync_outbox SET attempts = attempts + 1 WHERE op_id = ?1",
            [id],
        )?;
    }
    Ok(())
}

/// Removes operations the service acknowledged.
pub fn ack(conn: &mut Connection, op_ids: &[String]) -> StoreResult<()> {
    let tx = conn.transaction()?;
    for id in op_ids {
        tx.execute("DELETE FROM sync_outbox WHERE op_id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(())
}

/// Changes on this computer not yet on the service, counted per record ("3 changes").
pub fn pending(conn: &Connection) -> StoreResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM (
           SELECT kind, record_id FROM sync_outbox
           UNION
           SELECT d.kind, d.record_id FROM sync_dirty d
           WHERE NOT (d.kind = 'session' AND EXISTS (SELECT 1 FROM sessions s WHERE s.id = d.record_id AND s.outcome = 'running'))
             AND NOT (d.kind = 'break' AND EXISTS (SELECT 1 FROM breaks b WHERE b.id = d.record_id AND b.ended_at IS NULL))
         )",
        [],
        |r| r.get(0),
    )?)
}

const EPOCH: &str = "sync_epoch";
const DELETE_REQUEST: &str = "account_delete_request";
const CREATED_AT: &str = "created_at";
const ACCOUNT_DELETED: &str = "account_deleted";

/// The account epoch this profile syncs against, once the service told it (US-131).
pub fn epoch(conn: &Connection) -> StoreResult<Option<i64>> {
    let v: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [EPOCH], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(v.and_then(|v| v.parse().ok()))
}

/// Binds the profile to an epoch only if it has none yet.
pub fn set_epoch(conn: &Connection, epoch: i64) -> StoreResult<()> {
    conn.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
        params![EPOCH, epoch.to_string()],
    )?;
    Ok(())
}

/// When this profile was first opened on this computer. Work older than the account's last
/// deletion is never uploaded into the generation that followed it (US-131).
pub fn created_at(conn: &Connection) -> StoreResult<Option<i64>> {
    let v: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [CREATED_AT], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(v.and_then(|v| v.parse().ok()))
}

/// Records that the account's synced data was deleted: this profile never contacts the
/// service again.
pub fn set_account_deleted(conn: &Connection) -> StoreResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')",
        [ACCOUNT_DELETED],
    )?;
    Ok(())
}

pub fn account_deleted(conn: &Connection) -> StoreResult<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM meta WHERE key = ?1",
            [ACCOUNT_DELETED],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// The id of this profile's account deletion request, created once and reused by retries.
pub fn delete_request(conn: &Connection) -> StoreResult<String> {
    conn.execute(
        "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
        params![DELETE_REQUEST, Uuid::now_v7().simple().to_string()],
    )?;
    Ok(conn.query_row(
        "SELECT value FROM meta WHERE key = ?1",
        [DELETE_REQUEST],
        |r| r.get(0),
    )?)
}

pub fn cursor(conn: &Connection) -> StoreResult<i64> {
    Ok(
        conn.query_row("SELECT cursor FROM sync_state WHERE id = 1", [], |r| {
            r.get(0)
        })?,
    )
}

fn local_clock(
    tx: &Transaction<'_>,
    kind: &str,
    id: &str,
    field: &str,
) -> StoreResult<Option<String>> {
    Ok(tx
        .query_row(
            "SELECT hlc FROM sync_clock WHERE kind = ?1 AND record_id = ?2 AND field = ?3",
            params![kind, id, field],
            |r| r.get(0),
        )
        .optional()?)
}

fn set_clock(
    tx: &Transaction<'_>,
    kind: &str,
    id: &str,
    field: &str,
    hlc: &str,
) -> StoreResult<()> {
    tx.execute(
        "INSERT OR REPLACE INTO sync_clock (kind, record_id, field, hlc) VALUES (?1, ?2, ?3, ?4)",
        params![kind, id, field, hlc],
    )?;
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    task_id: Option<String>,
    start: i64,
    end: i64,
}

#[derive(Deserialize)]
struct Gap {
    id: String,
    start: i64,
    end: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionCore {
    device_id: String,
    category: String,
    started_at: i64,
    ended_at: Option<i64>,
    outcome: String,
    credited_at: Option<i64>,
    credit_day: Option<String>,
    segments: Vec<Segment>,
    gap: Option<Gap>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BreakCore {
    device_id: String,
    after_session_id: Option<String>,
    started_at: i64,
    deadline: i64,
    ended_at: i64,
}

/// Which incoming fields beat the local ones. `deleted` is sticky: a delete wins over any
/// concurrent edit (P17).
fn winners<'a>(
    tx: &Transaction<'_>,
    rec: &'a Record,
) -> StoreResult<Vec<(&'a str, &'a FieldValue)>> {
    let mut out = Vec::new();
    for (name, fv) in &rec.fields {
        if Hlc::parse(&fv.hlc).is_none() {
            continue;
        }
        let local = local_clock(tx, &rec.kind, &rec.id, name)?;
        if local.as_deref().map_or(true, |l| fv.hlc.as_str() > l) {
            out.push((name.as_str(), fv));
        }
    }
    Ok(out)
}

fn apply_task(tx: &Transaction<'_>, rec: &Record) -> StoreResult<bool> {
    let wins = winners(tx, rec)?;
    if wins.is_empty() {
        return Ok(false);
    }
    let exists: bool = tx
        .query_row("SELECT 1 FROM tasks WHERE id = ?1", [&rec.id], |_| Ok(()))
        .optional()?
        .is_some();
    if !exists {
        let title = rec
            .fields
            .get("title")
            .and_then(|f| f.v.as_str())
            .map(validate_title);
        let created = rec.fields.get("created_at").and_then(|f| f.v.as_i64());
        let (Some(Ok(title)), Some(created)) = (title, created) else {
            return Ok(false);
        };
        tx.execute(
            "INSERT INTO tasks (id, title, created_at) VALUES (?1, ?2, ?3)",
            params![rec.id, title, created],
        )?;
    }
    let mut changed = false;
    for (name, fv) in wins {
        let ok = match name {
            "title" => match fv.v.as_str().map(validate_title) {
                Some(Ok(t)) => {
                    tx.execute(
                        "UPDATE tasks SET title = ?2 WHERE id = ?1",
                        params![rec.id, t],
                    )? > 0
                }
                _ => false,
            },
            "estimate" => {
                let e = fv.v.as_i64();
                if (fv.v.is_null() || e.is_some()) && validate_estimate(e).is_ok() {
                    tx.execute(
                        "UPDATE tasks SET estimate = ?2 WHERE id = ?1",
                        params![rec.id, e],
                    )? > 0
                } else {
                    false
                }
            }
            "done_at" => {
                let d = fv.v.as_i64();
                if fv.v.is_null() || d.is_some() {
                    tx.execute(
                        "UPDATE tasks SET done_at = ?2 WHERE id = ?1",
                        params![rec.id, d],
                    )? > 0
                } else {
                    false
                }
            }
            "archived_at" => {
                let a = fv.v.as_i64();
                if fv.v.is_null() || a.is_some() {
                    tx.execute(
                        "UPDATE tasks SET archived_at = ?2 WHERE id = ?1",
                        params![rec.id, a],
                    )? > 0
                } else {
                    false
                }
            }
            "deleted" => match fv.v.as_bool() {
                Some(true) => {
                    tx.execute("UPDATE tasks SET deleted = 1 WHERE id = ?1", [&rec.id])? > 0
                }
                Some(false) => true,
                None => false,
            },
            "created_at" => true,
            _ => false,
        };
        if ok {
            set_clock(tx, &rec.kind, &rec.id, name, &fv.hlc)?;
            changed = true;
        }
    }
    Ok(changed)
}

fn apply_session(tx: &Transaction<'_>, rec: &Record) -> StoreResult<bool> {
    let running: bool = tx
        .query_row(
            "SELECT outcome = 'running' FROM sessions WHERE id = ?1",
            [&rec.id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    if running {
        return Ok(false);
    }
    let wins = winners(tx, rec)?;
    let core_wins = wins.iter().any(|(n, _)| *n == "core");
    let exists: bool = tx
        .query_row(
            "SELECT 1 FROM sessions WHERE id = ?1",
            [&rec.id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if !exists && !core_wins {
        return Ok(false);
    }
    // This computer's own versioned attribution, in segment order, before a snapshot
    // rewrites the segments.
    let local_links: Vec<Option<String>> = {
        let mut stmt =
            tx.prepare("SELECT task_id FROM segments WHERE session_id = ?1 ORDER BY start, id")?;
        let rows = stmt
            .query_map([&rec.id], |r| r.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let had_local_link = local_clock(tx, &rec.kind, &rec.id, "link")?.is_some();
    let mut changed = false;
    let mut rowids: Vec<i64> = Vec::new();
    if let Some((_, fv)) = wins.iter().find(|(n, _)| *n == "core") {
        let Ok(core) = serde_json::from_value::<SessionCore>(fv.v.clone()) else {
            return Ok(false);
        };
        let shape_ok = matches!(core.outcome.as_str(), "partial" | "completed")
            && (core.outcome == "completed") == core.credited_at.is_some()
            && valid_id(&core.device_id)
            && !core.category.is_empty()
            && core.category.chars().count() <= 40
            && core.segments.len() <= 500
            && core
                .segments
                .iter()
                .all(|s| s.end >= s.start && s.task_id.as_deref().map_or(true, valid_id))
            && core.gap.as_ref().map_or(true, |g| {
                valid_id(&g.id) && g.end.map_or(true, |e| e >= g.start)
            });
        if !shape_ok {
            return Ok(false);
        }
        // `category` is a versioned field of its own: a snapshot never overwrites a local one.
        tx.execute(
            "INSERT INTO sessions (id, device_id, category, started_at, ended_at, outcome, credited_at, credit_day)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET device_id = excluded.device_id,
               started_at = excluded.started_at, ended_at = excluded.ended_at, outcome = excluded.outcome,
               credited_at = excluded.credited_at, credit_day = excluded.credit_day",
            params![rec.id, core.device_id, core.category, core.started_at, core.ended_at, core.outcome, core.credited_at, core.credit_day],
        )?;
        tx.execute("DELETE FROM segments WHERE session_id = ?1", [&rec.id])?;
        for s in &core.segments {
            tx.execute(
                "INSERT INTO segments (session_id, task_id, start, end) VALUES (?1, ?2, ?3, ?4)",
                params![rec.id, s.task_id, s.start, s.end],
            )?;
            rowids.push(tx.last_insert_rowid());
        }
        match &core.gap {
            Some(g) => {
                tx.execute(
                    "INSERT INTO gaps (id, session_id, start, end) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(session_id) DO UPDATE SET start = excluded.start, end = excluded.end",
                    params![g.id, rec.id, g.start, g.end],
                )?;
            }
            None => {
                tx.execute("DELETE FROM gaps WHERE session_id = ?1", [&rec.id])?;
            }
        }
        set_clock(tx, &rec.kind, &rec.id, "core", &fv.hlc)?;
        changed = true;
    }
    let mut link_applied = false;
    if let Some((_, fv)) = wins.iter().find(|(n, _)| *n == "link") {
        // A delete beats a concurrent edit (P17): a to-do this computer deleted leaves the
        // session untitled. A to-do that has not arrived yet is kept, and joins up later.
        let task_id: Option<Option<String>> = match &fv.v {
            Value::Null => Some(None),
            Value::String(s) if valid_id(s) => {
                let deleted: bool = tx
                    .query_row("SELECT deleted FROM tasks WHERE id = ?1", [s], |r| {
                        r.get::<_, i64>(0)
                    })
                    .optional()?
                    .unwrap_or(0)
                    != 0;
                Some((!deleted).then(|| s.clone()))
            }
            _ => None,
        };
        if let Some(task_id) = task_id {
            tx.execute(
                "UPDATE segments SET task_id = ?2 WHERE session_id = ?1 AND task_id IS NOT ?2",
                params![rec.id, task_id],
            )?;
            set_clock(tx, &rec.kind, &rec.id, "link", &fv.hlc)?;
            changed = true;
            link_applied = true;
        }
    }
    if !link_applied && core_wins && had_local_link && rowids.len() == local_links.len() {
        // The snapshot only carries timing here: this computer's own link outranks it.
        for (rowid, task_id) in rowids.iter().zip(local_links.iter()) {
            tx.execute(
                "UPDATE segments SET task_id = ?2 WHERE id = ?1",
                params![rowid, task_id],
            )?;
        }
    }
    if let Some((_, fv)) = wins.iter().find(|(n, _)| *n == "category") {
        if let Some(c) = fv.v.as_str().and_then(|c| validate_category(c).ok()) {
            tx.execute(
                "UPDATE sessions SET category = ?2 WHERE id = ?1",
                params![rec.id, c],
            )?;
            set_clock(tx, &rec.kind, &rec.id, "category", &fv.hlc)?;
            changed = true;
        }
    }
    if let Some((_, fv)) = wins.iter().find(|(n, _)| *n == "extra_min") {
        if let Some(m) = fv.v.as_i64() {
            let n = tx.execute(
                "UPDATE gaps SET extra_min = ?2 WHERE session_id = ?1 AND end IS NOT NULL AND ?2 BETWEEN 0 AND (end - start) / 60000",
                params![rec.id, m],
            )?;
            if n > 0 {
                set_clock(tx, &rec.kind, &rec.id, "extra_min", &fv.hlc)?;
                changed = true;
            }
        }
    }
    Ok(changed)
}

fn apply_break(tx: &Transaction<'_>, rec: &Record) -> StoreResult<bool> {
    let open: bool = tx
        .query_row(
            "SELECT ended_at IS NULL FROM breaks WHERE id = ?1",
            [&rec.id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    if open {
        return Ok(false);
    }
    let wins = winners(tx, rec)?;
    let Some((_, fv)) = wins.iter().find(|(n, _)| *n == "core") else {
        return Ok(false);
    };
    let Ok(b) = serde_json::from_value::<BreakCore>(fv.v.clone()) else {
        return Ok(false);
    };
    if !valid_id(&b.device_id) || b.after_session_id.as_deref().is_some_and(|a| !valid_id(a)) {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO breaks (id, device_id, after_session_id, started_at, deadline, ended_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET device_id = excluded.device_id, after_session_id = excluded.after_session_id,
           started_at = excluded.started_at, deadline = excluded.deadline, ended_at = excluded.ended_at",
        params![rec.id, b.device_id, b.after_session_id, b.started_at, b.deadline, b.ended_at],
    )?;
    set_clock(tx, &rec.kind, &rec.id, "core", &fv.hlc)?;
    Ok(true)
}

#[derive(Deserialize)]
struct WaterCore {
    at: i64,
    kind: String,
    #[serde(default)]
    ml: Option<i64>,
    #[serde(default)]
    name: Option<String>,
}

/// A drink or skip from another computer. Logs never change once written, so an id seen
/// before is ignored and a replayed page can't log the same drink twice. A sticky `deleted`
/// tombstone removes the drink locally and stops it (or a later core for the same id) from
/// ever being inserted.
fn apply_water(tx: &Transaction<'_>, rec: &Record) -> StoreResult<bool> {
    let wins = winners(tx, rec)?;
    if wins.is_empty() {
        return Ok(false);
    }
    let local_gone = tx
        .query_row(
            "SELECT 1 FROM water_deleted WHERE id = ?1",
            [&rec.id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    let incoming_gone = wins
        .iter()
        .any(|(name, fv)| *name == "deleted" && fv.v == json!(true));
    let tombstoned = local_gone || incoming_gone;
    let mut changed = false;
    for (name, fv) in wins {
        match name {
            "deleted" => {
                if fv.v != json!(true) {
                    continue;
                }
                if !local_gone {
                    changed |= tx.execute(
                        "INSERT OR IGNORE INTO water_deleted (id) VALUES (?1)",
                        params![rec.id],
                    )? > 0;
                }
                changed |= tx.execute("DELETE FROM water WHERE id = ?1", params![rec.id])? > 0;
                set_clock(tx, &rec.kind, &rec.id, "deleted", &fv.hlc)?;
            }
            "core" => {
                let Ok(w) = serde_json::from_value::<WaterCore>(fv.v.clone()) else {
                    continue;
                };
                if !matches!(w.kind.as_str(), "drank" | "skip") || w.at <= 0 {
                    continue;
                }
                if !tombstoned {
                    let drank = w.kind == "drank";
                    let ml = w.ml.filter(|ml| {
                        drank
                            && (crate::water::AMOUNT_ML_MIN..=crate::water::AMOUNT_ML_MAX)
                                .contains(ml)
                    });
                    let name = w.name.filter(|n| {
                        drank
                            && !n.trim().is_empty()
                            && n.chars().count() <= crate::water::SERVING_NAME_MAX
                    });
                    changed |= tx.execute(
                        "INSERT OR IGNORE INTO water (id, at, kind, ml, name) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![rec.id, w.at, w.kind, ml, name],
                    )? > 0;
                }
                set_clock(tx, &rec.kind, &rec.id, "core", &fv.hlc)?;
            }
            _ => {}
        }
    }
    Ok(changed)
}

/// Applies one pulled page and advances the cursor in the same transaction (TRD §6.3), so a
/// crash leaves either the whole page applied or none of it. Local edits are stamped in the same
/// write transaction, so the comparison sees their clocks and no edit can land in between. A
/// storage error rolls the whole page back; only malformed records are skipped. Returns how many records changed this computer's data.
pub fn apply_page(
    conn: &mut Connection,
    account_id: &str,
    records: &[Record],
    next_cursor: i64,
) -> StoreResult<usize> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    stamp_tx(&tx, account_id)?;
    let device = device_id(&tx)?;
    tx.execute("UPDATE sync_state SET applying = 1 WHERE id = 1", [])?;
    let mut last = last_hlc(&tx)?;
    let mut changed = 0;
    for rec in records {
        if !valid_id(&rec.id) {
            continue;
        }
        let applied = match rec.kind.as_str() {
            "task" => apply_task(&tx, rec)?,
            "session" => apply_session(&tx, rec)?,
            "break" => apply_break(&tx, rec)?,
            "water" => apply_water(&tx, rec)?,
            _ => false,
        };
        changed += usize::from(applied);
        for fv in rec.fields.values() {
            if let Some(h) = Hlc::parse(&fv.hlc) {
                if last.as_ref().map_or(true, |l| &h > l) {
                    last = Some(Hlc {
                        device: device.clone(),
                        ..h
                    });
                }
            }
        }
    }
    if let Some(h) = &last {
        set_hlc(&tx, h)?;
    }
    tx.execute(
        "UPDATE sync_state SET applying = 0, cursor = MAX(cursor, ?1) WHERE id = 1",
        [next_cursor],
    )?;
    tx.commit()?;
    Ok(changed)
}

/// What a signed-out profile holds that could move into an account (P13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalData {
    pub tasks: i64,
    pub sessions: i64,
    /// Drinks and skips logged while signed out; they move and sync like the rest (TRD §6.3).
    pub drinks: i64,
}

pub fn local_data(conn: &Connection) -> StoreResult<LocalData> {
    Ok(LocalData {
        tasks: conn.query_row("SELECT COUNT(*) FROM tasks WHERE deleted = 0", [], |r| {
            r.get(0)
        })?,
        sessions: conn.query_row(
            "SELECT COUNT(*) FROM sessions WHERE outcome != 'running'",
            [],
            |r| r.get(0),
        )?,
        drinks: conn.query_row(
            "SELECT COUNT(*) FROM water WHERE kind IN ('drank', 'skip')",
            [],
            |r| r.get(0),
        )?,
    })
}

const MERGE_DECLINED: &str = "merge_local_declined";

pub fn merge_declined(conn: &Connection) -> StoreResult<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM meta WHERE key = ?1",
            [MERGE_DECLINED],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn decline_merge(conn: &Connection) -> StoreResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')",
        [MERGE_DECLINED],
    )?;
    Ok(())
}

/// Moves the signed-out profile's to-dos, finished work and water logs into the account profile (P13).
/// First copies (ignoring rows already there, so a retry after a crash is harmless), then
/// removes the moved rows from the local profile, so they can never move into a second account.
/// Copied rows fire the change triggers and upload like any local edit.
pub fn move_local_into(account: &mut Connection, local_path: &Path) -> StoreResult<LocalData> {
    drop(open(local_path)?);
    account.execute(
        "ATTACH DATABASE ?1 AS lp",
        [local_path.to_string_lossy().as_ref()],
    )?;
    let result = (|| -> StoreResult<LocalData> {
        let tx = account.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "CREATE TEMP TABLE mv_sessions AS
               SELECT id FROM lp.sessions WHERE outcome != 'running' AND id NOT IN (SELECT id FROM main.sessions);
             CREATE TEMP TABLE mv_tasks AS
               SELECT id FROM lp.tasks WHERE id NOT IN (SELECT id FROM main.tasks);
             CREATE TEMP TABLE mv_water AS
               SELECT id FROM lp.water WHERE kind IN ('drank', 'skip') AND id NOT IN (SELECT id FROM main.water);
             INSERT INTO main.tasks (id, title, estimate, created_at, done_at, deleted, archived_at)
               SELECT id, title, estimate, created_at, done_at, deleted, archived_at FROM lp.tasks WHERE id IN (SELECT id FROM temp.mv_tasks);
             INSERT INTO main.sessions (id, device_id, category, started_at, ended_at, outcome, credited_at, credit_day)
               SELECT id, device_id, category, started_at, ended_at, outcome, credited_at, credit_day
               FROM lp.sessions WHERE id IN (SELECT id FROM temp.mv_sessions);
             INSERT INTO main.segments (session_id, task_id, start, end)
               SELECT session_id, task_id, start, end FROM lp.segments
               WHERE session_id IN (SELECT id FROM temp.mv_sessions) ORDER BY id;
             INSERT INTO main.gaps (id, session_id, start, end, extra_min)
               SELECT id, session_id, start, end, extra_min FROM lp.gaps
               WHERE session_id IN (SELECT id FROM temp.mv_sessions);
             INSERT OR IGNORE INTO main.breaks (id, device_id, after_session_id, started_at, deadline, ended_at)
               SELECT id, device_id, after_session_id, started_at, deadline, ended_at FROM lp.breaks WHERE ended_at IS NOT NULL;
             INSERT OR IGNORE INTO main.water (id, at, kind, ml, name)
               SELECT id, at, kind, ml, name FROM lp.water WHERE id IN (SELECT id FROM temp.mv_water);",
        )?;
        let moved = LocalData {
            tasks: tx.query_row("SELECT COUNT(*) FROM temp.mv_tasks", [], |r| r.get(0))?,
            sessions: tx.query_row("SELECT COUNT(*) FROM temp.mv_sessions", [], |r| r.get(0))?,
            drinks: tx.query_row("SELECT COUNT(*) FROM temp.mv_water", [], |r| r.get(0))?,
        };
        tx.execute_batch(
            "DROP TABLE temp.mv_sessions; DROP TABLE temp.mv_tasks; DROP TABLE temp.mv_water;",
        )?;
        tx.commit()?;
        let tx = account.transaction()?;
        tx.execute_batch(
            "DELETE FROM lp.gaps WHERE session_id IN (SELECT id FROM main.sessions);
             DELETE FROM lp.segments WHERE session_id IN (SELECT id FROM main.sessions);
             DELETE FROM lp.breaks WHERE ended_at IS NOT NULL AND id IN (SELECT id FROM main.breaks);
             DELETE FROM lp.sessions WHERE outcome != 'running' AND id IN (SELECT id FROM main.sessions);
             DELETE FROM lp.water WHERE kind IN ('drank', 'skip') AND id IN (SELECT id FROM main.water);
             DELETE FROM lp.tasks WHERE id IN (SELECT id FROM main.tasks)
               AND id NOT IN (SELECT task_id FROM lp.segments WHERE task_id IS NOT NULL);
             DELETE FROM lp.sync_dirty;",
        )?;
        tx.commit()?;
        Ok(moved)
    })();
    let _ = account.execute("DETACH DATABASE lp", []);
    result
}
