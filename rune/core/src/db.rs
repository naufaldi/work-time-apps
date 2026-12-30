use rusqlite::{params, Connection, OptionalExtension};

use crate::model::CmdResult;

/// Migration 6. Timed water reminders and Undo tombstones. The water table is rebuilt with a
/// nullable `break_id` (NULL marks a timed reminder; break cards keep their break id), copying
/// every existing log, date and answer verbatim. Undo records its id in `water_deleted`, which
/// queues the sticky `deleted` field on the same water sync record.
pub const WATER_TIMED_SCHEMA: &str = r#"
DROP TABLE IF EXISTS water_v2;
CREATE TABLE water_v2 (
  id TEXT PRIMARY KEY,
  at INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('drank','skip','nudge')),
  break_id TEXT,
  answer TEXT CHECK (answer IS NULL OR answer IN ('drank','skip')),
  answered_at INTEGER,
  CHECK (kind = 'nudge' OR answer IS NULL),
  CHECK (break_id IS NULL OR kind = 'nudge')
);
INSERT INTO water_v2 (id, at, kind, break_id, answer, answered_at)
  SELECT id, at, kind, break_id, answer, answered_at FROM water;
DROP TABLE water;
ALTER TABLE water_v2 RENAME TO water;
CREATE INDEX water_kind_at ON water(kind, at);
DROP TRIGGER IF EXISTS sync_water_insert;
CREATE TRIGGER sync_water_insert AFTER INSERT ON water
WHEN new.kind IN ('drank', 'skip') AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('water', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TABLE IF NOT EXISTS water_deleted (id TEXT PRIMARY KEY);
DROP TRIGGER IF EXISTS sync_water_undo;
CREATE TRIGGER sync_water_undo AFTER INSERT ON water_deleted
WHEN (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('water', new.id, 'deleted', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
"#;

/// Migration 7. Start fresh (NAU-353): an archived to-do leaves Today but keeps its row, effort
/// and History. `archived_at` syncs as one last-writer-wins field (NULL means restored). A new
/// to-do queues it only when it arrives archived, so ordinary new to-dos upload as before.
/// The column is added by `migrate` first, only when missing, so a replay is harmless.
pub const TASK_ARCHIVE_SCHEMA: &str = r#"
DROP TRIGGER IF EXISTS sync_task_archived_insert;
CREATE TRIGGER sync_task_archived_insert AFTER INSERT ON tasks
WHEN new.archived_at IS NOT NULL AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('task', new.id, 'archived_at', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
DROP TRIGGER IF EXISTS sync_task_archived;
CREATE TRIGGER sync_task_archived AFTER UPDATE OF archived_at ON tasks
WHEN old.archived_at IS NOT new.archived_at AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('task', new.id, 'archived_at', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
"#;

/// Migration 8. Water amounts (NAU-363): a drink keeps the millilitres and label of the serving
/// it was logged with. Columns are added by `migrate` only when missing, so a replay is
/// harmless; every earlier drink keeps NULL, meaning its amount is unknown, never guessed.
/// `water_removed` keeps a removed drink on this computer for a few minutes so Undo can put it
/// back; it never syncs.
pub const WATER_AMOUNT_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS water_removed (
  id TEXT PRIMARY KEY,
  at INTEGER NOT NULL,
  ml INTEGER,
  name TEXT,
  removed_at INTEGER NOT NULL
);
"#;

const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE tasks (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
  estimate INTEGER CHECK (estimate IS NULL OR estimate BETWEEN 1 AND 4),
  created_at INTEGER NOT NULL,
  done_at INTEGER,
  deleted INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE sessions (
  id TEXT PRIMARY KEY,
  device_id TEXT NOT NULL,
  category TEXT NOT NULL DEFAULT 'General',
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  outcome TEXT NOT NULL CHECK (outcome IN ('running','partial','completed')),
  credited_at INTEGER,
  credit_day TEXT,
  CHECK ((outcome = 'completed') = (credited_at IS NOT NULL))
);
CREATE TABLE segments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id TEXT NOT NULL REFERENCES sessions(id),
  task_id TEXT REFERENCES tasks(id),
  start INTEGER NOT NULL,
  end INTEGER NOT NULL,
  CHECK (end >= start)
);
CREATE INDEX segments_session ON segments(session_id);
CREATE INDEX segments_task ON segments(task_id);
CREATE TABLE gaps (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL UNIQUE REFERENCES sessions(id),
  start INTEGER NOT NULL,
  end INTEGER,
  extra_min INTEGER NOT NULL DEFAULT 0 CHECK (extra_min >= 0)
);
CREATE TABLE breaks (
  id TEXT PRIMARY KEY,
  device_id TEXT NOT NULL,
  after_session_id TEXT REFERENCES sessions(id),
  started_at INTEGER NOT NULL,
  deadline INTEGER NOT NULL,
  ended_at INTEGER
);
CREATE TABLE notifications (
  key TEXT PRIMARY KEY,
  attempted_at INTEGER NOT NULL,
  result TEXT NOT NULL
);
CREATE TABLE runtime (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  phase_json TEXT NOT NULL,
  heartbeat_at INTEGER
);
"#,
    crate::sync_schema::SCHEMA,
    r#"
CREATE TABLE water (
  id TEXT PRIMARY KEY,
  at INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('drank','skip','nudge')),
  break_id TEXT,
  answer TEXT CHECK (answer IS NULL OR answer IN ('drank','skip')),
  answered_at INTEGER,
  CHECK ((kind = 'nudge') = (break_id IS NOT NULL)),
  CHECK (kind = 'nudge' OR answer IS NULL)
);
CREATE INDEX water_kind_at ON water(kind, at);
"#,
    crate::sync_schema::WATER_SCHEMA,
    crate::sync_schema::EDIT_SCHEMA,
    WATER_TIMED_SCHEMA,
    TASK_ARCHIVE_SCHEMA,
    WATER_AMOUNT_SCHEMA,
    "CREATE INDEX IF NOT EXISTS water_open ON water(break_id, at) WHERE kind = 'nudge' AND answer IS NULL;",
    "DROP INDEX IF EXISTS segments_session;
     CREATE INDEX segments_session ON segments(session_id, end);",
];

fn has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names.iter().any(|n| n == column))
}

pub fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
        let tx = conn.transaction()?;
        if *sql == TASK_ARCHIVE_SCHEMA && !has_column(&tx, "tasks", "archived_at")? {
            tx.execute_batch("ALTER TABLE tasks ADD COLUMN archived_at INTEGER;")?;
        }
        if *sql == WATER_AMOUNT_SCHEMA {
            if !has_column(&tx, "water", "ml")? {
                tx.execute_batch(
                    "ALTER TABLE water ADD COLUMN ml INTEGER CHECK (ml IS NULL OR ml BETWEEN 1 AND 5000);",
                )?;
            }
            if !has_column(&tx, "water", "name")? {
                tx.execute_batch("ALTER TABLE water ADD COLUMN name TEXT;")?;
            }
        }
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub(crate) fn meta(conn: &Connection, key: &str) -> CmdResult<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

pub(crate) fn put_meta(conn: &Connection, key: &str, value: &str) -> CmdResult<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub(crate) fn delete_meta(conn: &Connection, key: &str) -> CmdResult<()> {
    conn.execute("DELETE FROM meta WHERE key = ?1", [key])?;
    Ok(())
}
