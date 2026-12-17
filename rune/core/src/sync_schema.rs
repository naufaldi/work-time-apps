//! The sync tables and change-capture triggers the migrations install (TRD §6.3). They live
//! with the migrations so every profile database has the same shape; the sync adapter that
//! reads and writes them is a separate crate.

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
