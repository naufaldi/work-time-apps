//! How pulled History edits apply (US-110, US-120, P15, P17): `link` and `category` are
//! versioned fields of a finished session, `core` stays the append-only snapshot. Driven
//! through the real store against a profile database, with no network.
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::account::sync::store::{self, FieldValue, Record};
use rusqlite::Connection;
use work_time_core::engine::Engine;

const MIN: i64 = 60_000;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;
const ACCOUNT: &str = "user_ana";

static N: AtomicU32 = AtomicU32::new(0);

struct Profile {
    db: PathBuf,
    engine: Engine,
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.db.parent().unwrap());
    }
}

fn profile() -> Profile {
    let dir = std::env::temp_dir().join(format!(
        "wt-session-edits-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("work-time.db");
    Profile {
        engine: Engine::open(&db, T0).unwrap(),
        db,
    }
}

impl Profile {
    fn count(&self, q: &str) -> i64 {
        Connection::open(&self.db)
            .unwrap()
            .query_row(q, [], |r| r.get(0))
            .unwrap()
    }

    fn text(&self, q: &str) -> String {
        Connection::open(&self.db)
            .unwrap()
            .query_row(q, [], |r| r.get(0))
            .unwrap()
    }

    fn sql(&self, q: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute_batch(q)
            .unwrap();
    }

    fn apply(&self, records: &[Record], cursor: i64) -> usize {
        let mut c = store::open(&self.db).unwrap();
        store::apply_page(&mut c, ACCOUNT, records, cursor).unwrap()
    }

    fn task(&self, id: &str) -> work_time_core::model::TaskView {
        self.engine
            .tasks()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }
}

fn hlc(n: i64) -> String {
    format!("{:013}-0000-other", T0 + n)
}

fn field(v: serde_json::Value, n: i64) -> FieldValue {
    FieldValue { v, hlc: hlc(n) }
}

fn task_record(seq: i64) -> Record {
    Record {
        seq,
        kind: "task".into(),
        id: "task-remote".into(),
        fields: BTreeMap::from([
            ("title".into(), field(serde_json::json!("Write spec"), 1)),
            ("created_at".into(), field(serde_json::json!(T0), 1)),
        ]),
    }
}

/// A finished 25-minute session from another computer. `core_clock` is the clock of its
/// snapshot; the edit fields, when given, carry clock 3.
fn session_record(
    seq: i64,
    core_clock: i64,
    gap_end: i64,
    segment_task: Option<&str>,
    edits: Option<(serde_json::Value, serde_json::Value)>,
) -> Record {
    let mut fields = BTreeMap::from([(
        "core".into(),
        field(
            serde_json::json!({
                "deviceId": "other", "category": "General", "startedAt": T0, "endedAt": T0 + 25 * MIN,
                "outcome": "completed", "creditedAt": T0 + 25 * MIN, "creditDay": "2026-12-14",
                "segments": [{ "taskId": segment_task, "start": T0, "end": T0 + 25 * MIN }],
                "gap": { "id": "gap-remote", "start": T0 + 25 * MIN, "end": gap_end }
            }),
            core_clock,
        ),
    )]);
    if let Some((link, category)) = edits {
        fields.insert("link".into(), field(link, 3));
        fields.insert("category".into(), field(category, 3));
    }
    Record {
        seq,
        kind: "session".into(),
        id: "session-remote".into(),
        fields,
    }
}

const LINK: &str =
    "SELECT COALESCE(task_id, 'none') FROM segments WHERE session_id = 'session-remote'";
const CATEGORY: &str = "SELECT category FROM sessions WHERE id = 'session-remote'";

#[test]
fn a_pulled_link_and_category_apply_to_a_finished_session() {
    let p = profile();
    p.apply(
        &[
            task_record(1),
            session_record(
                2,
                2,
                T0 + 26 * MIN,
                None,
                Some((serde_json::json!("task-remote"), serde_json::json!("Study"))),
            ),
        ],
        2,
    );

    assert_eq!(
        p.text(LINK),
        "task-remote",
        "the link field re-attributes the session"
    );
    assert_eq!(p.text(CATEGORY), "Study", "the category field tags it");
    let t = p.task("task-remote");
    assert_eq!((t.pomodoros, t.focus_ms), (1, 25 * MIN));
    assert_eq!(
        p.count("SELECT COUNT(*) FROM sessions"),
        1,
        "no duplicate session"
    );
    assert_eq!(p.count("SELECT COUNT(*) FROM segments"), 1);
}

#[test]
fn a_newer_snapshot_keeps_this_computers_link() {
    let p = profile();
    p.apply(
        &[
            task_record(1),
            session_record(
                2,
                2,
                T0 + 25 * MIN,
                None,
                Some((serde_json::json!("task-remote"), serde_json::json!("Study"))),
            ),
        ],
        2,
    );
    // A newer snapshot of the same session, with the same link clock and no to-do on its
    // segments: the snapshot wins on timing, the link must stay.
    p.apply(
        &[session_record(
            3,
            5,
            T0 + 40 * MIN,
            None,
            Some((serde_json::json!("task-remote"), serde_json::json!("Study"))),
        )],
        3,
    );

    assert_eq!(p.text(LINK), "task-remote");
    assert_eq!(p.text(CATEGORY), "Study");
    assert_eq!(
        p.count("SELECT end FROM gaps WHERE session_id = 'session-remote'"),
        T0 + 40 * MIN,
        "the newer snapshot's timing still applies"
    );
    assert_eq!(p.task("task-remote").pomodoros, 1);
}

#[test]
fn a_link_to_a_to_do_this_computer_deleted_is_applied_as_untitled() {
    let p = profile();
    p.apply(&[task_record(1)], 1);
    p.sql("UPDATE tasks SET deleted = 1 WHERE id = 'task-remote'");
    p.apply(
        &[session_record(
            2,
            2,
            T0 + 26 * MIN,
            None,
            Some((serde_json::json!("task-remote"), serde_json::json!("Study"))),
        )],
        2,
    );

    assert_eq!(
        p.text(LINK),
        "none",
        "a delete beats a concurrent link: the session stays untitled"
    );
    assert_eq!(p.text(CATEGORY), "Study", "the category is unaffected");
    assert_eq!(
        p.count("SELECT COUNT(*) FROM segments"),
        1,
        "the minutes stay"
    );
}

#[test]
fn a_record_without_the_new_fields_applies_as_before() {
    let p = profile();
    p.apply(
        &[
            task_record(1),
            session_record(2, 2, T0 + 26 * MIN, Some("task-remote"), None),
        ],
        2,
    );

    assert_eq!(
        p.text(LINK),
        "task-remote",
        "the snapshot's own attribution applies"
    );
    assert_eq!(p.text(CATEGORY), "General");
    assert_eq!(p.task("task-remote").pomodoros, 1);
}

#[test]
fn an_unusable_link_or_category_is_ignored_and_leaves_no_clock() {
    let p = profile();
    p.apply(&[task_record(1)], 1);
    p.apply(
        &[session_record(
            2,
            2,
            T0 + 26 * MIN,
            None,
            Some((
                serde_json::json!("not a valid id"),
                serde_json::json!("x".repeat(41)),
            )),
        )],
        2,
    );
    assert_eq!(p.text(LINK), "none");
    assert_eq!(p.text(CATEGORY), "General");
    assert_eq!(
        p.count("SELECT COUNT(*) FROM sync_clock WHERE field IN ('link', 'category')"),
        0,
        "an ignored value leaves no clock behind"
    );

    // A later, usable edit still applies.
    p.apply(
        &[session_record(
            3,
            2,
            T0 + 26 * MIN,
            None,
            Some((serde_json::json!("task-remote"), serde_json::json!("Study"))),
        )],
        3,
    );
    assert_eq!(p.text(LINK), "task-remote");
    assert_eq!(p.text(CATEGORY), "Study");
}

#[test]
fn an_older_edit_never_overwrites_a_newer_one() {
    let p = profile();
    p.apply(&[task_record(1)], 1);
    p.apply(
        &[session_record(
            2,
            2,
            T0 + 26 * MIN,
            None,
            Some((serde_json::json!("task-remote"), serde_json::json!("Study"))),
        )],
        2,
    );
    // The same fields with an older clock: nothing changes.
    let mut older = session_record(
        3,
        2,
        T0 + 26 * MIN,
        None,
        Some((serde_json::json!(null), serde_json::json!("General"))),
    );
    for fv in older.fields.values_mut() {
        fv.hlc = hlc(1);
    }
    assert_eq!(p.apply(&[older], 3), 0, "nothing applied");
    assert_eq!(p.text(LINK), "task-remote");
    assert_eq!(p.text(CATEGORY), "Study");
}
