//! Upgrading copies (TRD §3.3): a profile database written by an earlier Work Time release at
//! any schema version opens in this crate with every row kept, ends at the current version with
//! the schema a fresh database has, and is ready to use. The older copies are built here from
//! the shipped baseline migrations, never from this crate's.
mod baseline_migrations;

use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate, TimeZone};
use rusqlite::{Connection, OptionalExtension};
use work_time_core::engine::{local_day, Engine};

use baseline_migrations::BASELINE;

const MIN: i64 = 60_000;
const V9: &str =
    "CREATE INDEX water_open ON water(break_id, at) WHERE kind = 'nudge' AND answer IS NULL";

/// Local wall time on 2026-12-14, so every row stays on one local day in any zone.
fn at(h: u32, m: u32) -> i64 {
    let day = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    Local
        .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
        .earliest()
        .unwrap()
        .timestamp_millis()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wt-migrations-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    let names = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    names.iter().any(|n| n == column)
}

/// Applies the shipped baseline's first `version` migrations as earlier releases did (including the
/// columns it adds before migrations 7 and 8), then writes the rows an app of that version
/// would have left: a done to-do with a completed focus and extra focus, an open to-do with a
/// partial focus, a running focus, an ended break, a drink, an open break card and one queued
/// sync change.
fn baseline_copy(path: &Path, version: usize) {
    let mut conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    for (i, sql) in BASELINE.into_iter().chain([V9]).enumerate().take(version) {
        let tx = conn.transaction().unwrap();
        if i == 6 && !has_column(&tx, "tasks", "archived_at") {
            tx.execute_batch("ALTER TABLE tasks ADD COLUMN archived_at INTEGER;")
                .unwrap();
        }
        if i == 7 {
            if !has_column(&tx, "water", "ml") {
                tx.execute_batch(
                    "ALTER TABLE water ADD COLUMN ml INTEGER CHECK (ml IS NULL OR ml BETWEEN 1 AND 5000);",
                )
                .unwrap();
            }
            if !has_column(&tx, "water", "name") {
                tx.execute_batch("ALTER TABLE water ADD COLUMN name TEXT;")
                    .unwrap();
            }
        }
        tx.execute_batch(sql).unwrap();
        tx.pragma_update(None, "user_version", (i + 1) as i64)
            .unwrap();
        tx.commit().unwrap();
    }

    let (t0, done, p0, p1, r0, r1, gap_end, brk_end) = (
        at(9, 0),
        at(9, 25),
        at(10, 0),
        at(10, 10),
        at(11, 0),
        at(11, 1),
        at(9, 35),
        at(9, 40),
    );
    let credit_day = local_day(done);
    conn.execute_batch(&format!(
        r#"
        INSERT INTO meta (key, value) VALUES
          ('device_id', 'dev-old'), ('created_at', '{t0}'), ('scenery', 'coast');
        INSERT INTO tasks (id, title, estimate, created_at, done_at, deleted) VALUES
          ('t-done', 'Write the report', 2, {t0}, {done}, 0),
          ('t-open', 'Read the brief', NULL, {t0}, NULL, 0);
        INSERT INTO sessions (id, device_id, category, started_at, ended_at, outcome, credited_at, credit_day) VALUES
          ('s-done', 'dev-old', 'Deep work', {t0}, {done}, 'completed', {done}, '{credit_day}'),
          ('s-partial', 'dev-old', 'General', {p0}, {p1}, 'partial', NULL, NULL),
          ('s-running', 'dev-old', 'General', {r0}, NULL, 'running', NULL, NULL);
        INSERT INTO segments (session_id, task_id, start, end) VALUES
          ('s-done', 't-done', {t0}, {done}),
          ('s-partial', 't-open', {p0}, {p1}),
          ('s-running', 't-open', {r0}, {r1});
        INSERT INTO gaps (id, session_id, start, end, extra_min) VALUES ('g-1', 's-done', {done}, {gap_end}, 3);
        INSERT INTO breaks (id, device_id, after_session_id, started_at, deadline, ended_at) VALUES
          ('b-1', 'dev-old', 's-done', {gap_end}, {brk_end}, {brk_end});
        INSERT INTO notifications (key, attempted_at, result) VALUES ('focus-done:s-done', {done}, 'sent');
        INSERT INTO runtime (id, phase_json, heartbeat_at) VALUES (1, '{{"kind":"idle"}}', {r1});
        "#,
    ))
    .unwrap();
    if version >= 3 {
        conn.execute_batch(&format!(
            r#"
            INSERT INTO water (id, at, kind, break_id, answer, answered_at) VALUES
              ('w-drank', {drank}, 'drank', NULL, NULL, NULL),
              ('w-nudge', {gap_end}, 'nudge', 'b-1', NULL, NULL);
            "#,
            drank = at(9, 5),
            gap_end = at(9, 35),
        ))
        .unwrap();
    }
    if version >= 7 {
        conn.execute(
            "INSERT INTO tasks (id, title, estimate, created_at, done_at, deleted, archived_at)
             VALUES ('t-archived', 'Old idea', NULL, ?1, NULL, 0, ?2)",
            [at(9, 0) - 2 * 24 * 60 * MIN, at(9, 0) - 24 * 60 * MIN],
        )
        .unwrap();
    }
    if version >= 2 {
        conn.execute(
            "INSERT OR REPLACE INTO sync_dirty (kind, record_id, field, changed_at) VALUES ('task', 't-done', 'title', ?1)",
            [at(9, 0)],
        )
        .unwrap();
    }
}

fn user_version(path: &Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

/// Every table, index and trigger with the SQL that created it.
fn schema(path: &Path) -> Vec<(String, String, String)> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT type, name, COALESCE(sql, '') FROM sqlite_master
             WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
        )
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn count(path: &Path, table: &str) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn dirty(path: &Path) -> Vec<(String, String, String)> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare("SELECT kind, record_id, field FROM sync_dirty ORDER BY kind, record_id, field")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn field(path: &Path, sql: &str) -> Option<String> {
    Connection::open(path)
        .unwrap()
        .query_row(sql, [], |r| r.get(0))
        .optional()
        .unwrap()
}

#[test]
fn a_fresh_database_has_the_schema_the_baseline_migrations_build() {
    let dir = temp_dir("fresh");
    let baseline = dir.join("baseline.db");
    baseline_copy(&baseline, 8);
    let core = dir.join("core.db");
    Engine::open(&core, at(9, 0)).unwrap();

    assert_eq!(user_version(&baseline), 8);
    assert_eq!(user_version(&core), 10);
    assert_eq!(upgraded_schema(schema(&baseline)), schema(&core));
    let objects: Vec<String> = schema(&core).into_iter().map(|(_, name, _)| name).collect();
    for expected in [
        "tasks",
        "sessions",
        "segments",
        "gaps",
        "breaks",
        "notifications",
        "runtime",
        "meta",
        "water",
        "water_deleted",
        "water_removed",
        "sync_state",
        "sync_dirty",
        "sync_clock",
        "sync_outbox",
        "sync_task_archived",
        "sync_water_undo",
    ] {
        assert!(
            objects.contains(&expected.to_string()),
            "missing {expected}"
        );
    }
}

#[test]
fn a_copy_from_every_earlier_version_upgrades_with_every_row_kept() {
    let fresh = temp_dir("reference").join("fresh.db");
    Engine::open(&fresh, at(9, 0)).unwrap();
    for version in 1..=9 {
        let dir = temp_dir(&format!("v{version}"));
        let db = dir.join("work-time.db");
        baseline_copy(&db, version);
        let rows: Vec<(&str, i64)> = [
            "tasks",
            "sessions",
            "segments",
            "gaps",
            "breaks",
            "notifications",
            "meta",
            "runtime",
        ]
        .into_iter()
        .map(|t| (t, count(&db, t)))
        .chain((version >= 3).then(|| ("water", count(&db, "water"))))
        .collect();

        let engine = Engine::open(&db, at(11, 10)).unwrap();

        assert_eq!(user_version(&db), 10, "version {version} reached 10");
        assert_eq!(schema(&db), schema(&fresh), "schema from v{version}");
        for (table, n) in &rows {
            assert_eq!(count(&db, table), *n, "{table} in v{version}");
        }
        if version < 3 {
            assert_eq!(count(&db, "water"), 0, "water starts empty in v{version}");
        }
        assert_eq!(
            field(&db, "SELECT value FROM meta WHERE key = 'device_id'").as_deref(),
            Some("dev-old"),
            "the device id survives v{version}"
        );
        assert_eq!(
            field(&db, "SELECT phase_json FROM runtime WHERE id = 1").as_deref(),
            Some(r#"{"kind":"idle"}"#),
            "the saved phase survives v{version}"
        );
        let columns: Vec<String> = Connection::open(&db)
            .unwrap()
            .prepare("PRAGMA table_info(tasks)")
            .unwrap()
            .query_map([], |r| r.get(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(columns.contains(&"archived_at".to_string()));

        // The upgraded copy is the same database to the app.
        let snap = engine.snapshot(at(11, 10)).unwrap();
        assert_eq!(snap.profile, "local");
        assert_eq!(snap.scenery, "coast");
        assert_eq!(snap.today.pomodoros, 1, "v{version}");
        // A day's focus time is every finished minute on it, the partial ones included.
        assert_eq!(snap.today.focus_ms, 38 * MIN, "v{version}");
        assert_eq!(snap.today.partial_ms, 10 * MIN, "v{version}");
        let done = snap.tasks.iter().find(|t| t.id == "t-done").unwrap();
        assert_eq!(done.pomodoros, 1);
        assert_eq!(done.focus_ms, 28 * MIN);
        assert_eq!(done.done_at, Some(at(9, 25)));
        let open = snap.tasks.iter().find(|t| t.id == "t-open").unwrap();
        assert_eq!(open.pomodoros, 0);
        assert_eq!(open.partial_ms, 10 * MIN);
        assert_eq!(snap.water.drinks_today, i64::from(version >= 3));
        assert_eq!(snap.archived.len(), usize::from(version >= 7));

        let week = engine.history(&local_day(at(9, 0)), at(11, 10)).unwrap();
        let day = week.selected;
        assert_eq!(day.pomodoros, 1);
        assert_eq!(day.focus_ms, 38 * MIN);
        assert_eq!(day.partial_ms, 10 * MIN);
        assert_eq!(day.break_ms, 5 * MIN);
        assert_eq!(day.drinks_logged, i64::from(version >= 3));
        let focus = day.entries.iter().find(|e| e.id == "s-done").unwrap();
        assert_eq!(focus.task_title.as_deref(), Some("Write the report"));
        assert_eq!(focus.extra_min, 3);
        assert!(
            focus.this_device,
            "the old device id still labels this computer"
        );

        // Opening and upgrading queue nothing the sync adapter didn't already hold, except
        // what the shipped migrations 2 and 4 queued for rows saved before them.
        let queued = dirty(&db);
        if version >= 2 {
            let had = dirty_before(&dir, version);
            if version == 3 {
                assert!(
                    queued.contains(&("water".into(), "w-drank".into(), "core".into())),
                    "v3 queues its drink once"
                );
                assert_eq!(queued.len(), had.len() + 1, "v3 queues only its drink");
            } else {
                assert_eq!(queued, had, "v{version} queues nothing new");
            }
        } else {
            for (kind, id, field) in [
                ("task", "t-done", "title"),
                ("task", "t-open", "created_at"),
                ("session", "s-done", "core"),
                ("break", "b-1", "core"),
            ] {
                assert!(
                    queued.contains(&(kind.into(), id.into(), field.into())),
                    "v1 queues {kind} {id} {field}"
                );
            }
            assert!(
                !queued
                    .iter()
                    .any(|(k, id, _)| k == "session" && id == "s-running"),
                "a running focus is never queued"
            );
        }
        drop(engine);
    }
}

/// The queued sync changes the copy already had before this crate opened it.
fn dirty_before(dir: &Path, version: usize) -> Vec<(String, String, String)> {
    let copy = dir.join("before.db");
    baseline_copy(&copy, version);
    dirty(&copy)
}

fn upgraded_schema(mut objects: Vec<(String, String, String)>) -> Vec<(String, String, String)> {
    objects.push(("index".into(), "water_open".into(), V9.into()));
    let index = objects
        .iter_mut()
        .find(|(_, name, _)| name == "segments_session")
        .unwrap();
    assert_eq!(
        index.2,
        "CREATE INDEX segments_session ON segments(session_id)"
    );
    index.2 = "CREATE INDEX segments_session ON segments(session_id, end)".into();
    objects.sort();
    objects
}

#[test]
fn a_current_baseline_copy_opens_unchanged() {
    let dir = temp_dir("v8-reopen");
    let db = dir.join("work-time.db");
    baseline_copy(&db, 8);
    let before = (schema(&db), dirty(&db), count(&db, "water"));

    let engine = Engine::open(&db, at(11, 10)).unwrap();
    drop(engine);

    assert_eq!(user_version(&db), 10);
    assert_eq!(schema(&db), upgraded_schema(before.0));
    let upgraded = schema(&db);
    Engine::open(&db, at(11, 11)).unwrap();
    assert_eq!(schema(&db), upgraded);
    assert_eq!(dirty(&db), before.1);
    assert_eq!(count(&db, "water"), before.2);
    assert_eq!(count(&db, "water_removed"), 0);
}

#[test]
fn a_failed_open_nudge_index_leaves_version_eight_retryable() {
    let db = temp_dir("failed-index").join("work-time.db");
    baseline_copy(&db, 8);
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch("CREATE TABLE water_open (id TEXT)")
        .unwrap();
    let before = (schema(&db), dirty(&db), count(&db, "water"));
    assert!(Engine::open(&db, at(11, 10)).is_err());
    assert_eq!(user_version(&db), 8);
    assert_eq!((schema(&db), dirty(&db), count(&db, "water")), before);
    conn.execute_batch("DROP TABLE water_open").unwrap();
    Engine::open(&db, at(11, 10)).unwrap();
    assert_eq!(user_version(&db), 10);
}

#[test]
fn a_failed_segment_rebuild_restores_the_old_index_until_retry() {
    let db = temp_dir("segment-retry").join("work-time.db");
    baseline_copy(&db, 9);
    let conn = Connection::open(&db).unwrap();
    conn.execute_batch("ALTER TABLE segments RENAME COLUMN end TO old_end")
        .unwrap();
    let before = (schema(&db), dirty(&db), count(&db, "segments"));
    assert!(Engine::open(&db, at(11, 10)).is_err());
    assert_eq!(user_version(&db), 9);
    assert_eq!((schema(&db), dirty(&db), count(&db, "segments")), before);
    conn.execute_batch("ALTER TABLE segments RENAME COLUMN old_end TO end")
        .unwrap();
    Engine::open(&db, at(11, 10)).unwrap();
    assert_eq!(user_version(&db), 10);
    let upgraded = schema(&db);
    conn.pragma_update(None, "user_version", 9).unwrap();
    Engine::open(&db, at(11, 10)).unwrap();
    assert_eq!(user_version(&db), 10);
    assert_eq!(schema(&db), upgraded);
    assert_eq!(dirty(&db), before.1);
}

#[test]
fn a_copy_that_already_has_the_archive_column_upgrades_without_adding_it_twice() {
    // A version 6 copy whose tasks table already carries `archived_at`, as an app that ran
    // the column step before the migration could leave it. The upgrade adds nothing twice.
    let dir = temp_dir("replay");
    let db = dir.join("work-time.db");
    baseline_copy(&db, 6);
    Connection::open(&db)
        .unwrap()
        .execute_batch("ALTER TABLE tasks ADD COLUMN archived_at INTEGER;")
        .unwrap();

    let engine = Engine::open(&db, at(11, 10)).unwrap();
    assert_eq!(user_version(&db), 10);
    assert_eq!(count(&db, "tasks"), 2);
    let snap = engine.snapshot(at(11, 10)).unwrap();
    assert_eq!(snap.tasks.len(), 2, "both to-dos are still in Today");
    assert_eq!(snap.archived.len(), 0);
}
