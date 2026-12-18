//! The eight migrations exactly as the Tauri baseline (`src-tauri/src/db.rs` and
//! `src-tauri/src/sync/store.rs` at b0015af) shipped them, in order. They are an independent
//! copy on purpose: a test builds a database the way the baseline did at each schema version,
//! then lets this crate upgrade it. If a migration here ever drifts from the baseline, the
//! schema of the upgraded copy stops matching a fresh one.

/// Baseline migration 1 (schema version 1).
pub const BASELINE_1: &str = r#"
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
"#;

/// Baseline migration 2 (schema version 2).
pub const BASELINE_2: &str = r#"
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

/// Baseline migration 3 (schema version 3).
pub const BASELINE_3: &str = r#"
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
"#;

/// Baseline migration 4 (schema version 4).
pub const BASELINE_4: &str = r#"
CREATE TRIGGER sync_water_insert AFTER INSERT ON water
WHEN new.kind IN ('drank', 'skip') AND (SELECT applying FROM sync_state WHERE id = 1) = 0
BEGIN
  INSERT OR REPLACE INTO sync_dirty VALUES ('water', new.id, 'core', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
INSERT OR REPLACE INTO sync_dirty (kind, record_id, field, changed_at)
  SELECT 'water', id, 'core', at FROM water WHERE kind IN ('drank', 'skip');
"#;

/// Baseline migration 5 (schema version 5).
pub const BASELINE_5: &str = r#"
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

/// Baseline migration 6 (schema version 6).
pub const BASELINE_6: &str = r#"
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

/// Baseline migration 7 (schema version 7).
pub const BASELINE_7: &str = r#"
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

/// Baseline migration 8 (schema version 8).
pub const BASELINE_8: &str = r#"
CREATE TABLE IF NOT EXISTS water_removed (
  id TEXT PRIMARY KEY,
  at INTEGER NOT NULL,
  ml INTEGER,
  name TEXT,
  removed_at INTEGER NOT NULL
);
"#;

pub const BASELINE: [&str; 8] = [
    BASELINE_1, BASELINE_2, BASELINE_3, BASELINE_4, BASELINE_5, BASELINE_6, BASELINE_7, BASELINE_8,
];
