//! Sync between two computers against the real sync service and a local fake Clerk, over HTTP.
//! The fixture (e2e/sync-fixture.ts) runs under Bun.
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::account::auth::{self, AuthConfig, AuthError, Tokens};
use crate::account::sync::store::{self, StoreError, StoreResult};
use crate::account::sync::{CycleError, CycleReport, Host, HttpTransport, SyncConfig, run_cycle};
use rusqlite::Connection;
use work_time_core::engine::Engine;
use work_time_core::model::TaskView;

const MIN: i64 = 60_000;
const SEC: i64 = 1_000;
const HOUR: i64 = 60 * MIN;
// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

struct Fixture {
    child: Child,
    issuer: String,
    sync: String,
    control: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn fixture() -> Fixture {
    let mut child = Command::new("bun")
        .arg("e2e/sync-fixture.ts")
        .current_dir(super::repo_root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("bun runs the sync fixture");
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&line).expect("fixture prints its URLs");
    Fixture {
        issuer: v["issuer"].as_str().unwrap().into(),
        sync: v["sync"].as_str().unwrap().into(),
        control: v["control"].as_str().unwrap().trim_end_matches('/').into(),
        child,
    }
}

impl Fixture {
    fn post(&self, path: &str, body: serde_json::Value) -> serde_json::Value {
        ureq::post(&format!("{}{path}", self.control))
            .send_json(body)
            .unwrap()
            .into_json()
            .unwrap()
    }

    /// A finished Clerk sign-in for this user.
    fn sign_in(&self, sub: &str) -> Tokens {
        let v = self.post("/mint", serde_json::json!({ "sub": sub }));
        Tokens {
            access_token: v["access_token"].as_str().unwrap().into(),
            refresh_token: Some(v["refresh_token"].as_str().unwrap().into()),
            expires_at: None,
        }
    }

    fn refreshes(&self) -> i64 {
        self.post("/stats", serde_json::json!({}))["refreshes"]
            .as_i64()
            .unwrap()
    }
}

static N: AtomicU32 = AtomicU32::new(0);

/// One computer: its profile database, its timer engine and its signed-in account.
struct Device {
    db: PathBuf,
    engine: Engine,
    account: String,
    tokens: Mutex<Tokens>,
    current: AtomicBool,
    expire_after_db_steps: Option<AtomicU32>,
    auth: AuthConfig,
    sync: SyncConfig,
}

impl Host for Device {
    fn is_current(&self) -> bool {
        self.current.load(Ordering::SeqCst)
    }
    fn account_id(&self) -> &str {
        &self.account
    }
    fn tokens(&self) -> Option<Tokens> {
        Some(self.tokens.lock().unwrap().clone())
    }
    fn refresh(&self, t: &Tokens) -> Option<Result<Tokens, AuthError>> {
        let r = auth::discover(&self.auth)
            .and_then(|d| auth::refresh(&self.auth, &d, t.refresh_token.as_deref().unwrap(), T0));
        if let Ok(t) = &r {
            *self.tokens.lock().unwrap() = t.clone();
        }
        Some(r)
    }
    fn with_db<T>(
        &self,
        f: impl FnOnce(&mut Connection) -> StoreResult<T>,
    ) -> Option<StoreResult<T>> {
        if !self.is_current() {
            return None;
        }
        let result = store::open(&self.db).and_then(|mut c| f(&mut c));
        if let Some(steps) = &self.expire_after_db_steps
            && steps.fetch_sub(1, Ordering::SeqCst) == 1
        {
            self.current.store(false, Ordering::SeqCst);
        }
        Some(result)
    }
}

fn device(f: &Fixture, account: &str, tokens: Tokens) -> Device {
    let dir = std::env::temp_dir().join(format!(
        "wt-sync-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("work-time.db");
    Device {
        engine: Engine::open(&db, T0).unwrap(),
        db,
        account: account.into(),
        tokens: Mutex::new(tokens),
        current: AtomicBool::new(true),
        expire_after_db_steps: None,
        auth: AuthConfig::parse(Some(f.issuer.clone()), Some("client_test".into()), None).unwrap(),
        sync: SyncConfig::parse(Some(f.sync.clone())).unwrap().unwrap(),
    }
}

impl Device {
    fn sync(&self) -> Result<CycleReport, CycleError> {
        run_cycle(self, &HttpTransport::new(&self.sync), true, T0)
    }

    fn sync_via(&self, url: &str) -> Result<CycleReport, CycleError> {
        let cfg = SyncConfig::parse(Some(url.into())).unwrap().unwrap();
        run_cycle(self, &HttpTransport::new(&cfg), true, T0)
    }

    /// Ticks every 15 s like the scheduler, so no sleep gap is detected.
    fn run(&mut self, from: i64, to: i64) {
        let mut t = from + 15 * SEC;
        while t < to {
            self.engine.tick(t).unwrap();
            t += 15 * SEC;
        }
        self.engine.tick(to).unwrap();
    }

    /// A full focus and its full break, starting at `at`. Returns when it ended.
    fn pomodoro(&mut self, at: i64, task: Option<String>) -> i64 {
        self.engine.start_focus(at, task).unwrap();
        self.run(at, at + 25 * MIN + SEC);
        let b = at + 26 * MIN;
        self.run(at + 25 * MIN + SEC, b);
        self.engine.start_break(b).unwrap();
        self.run(b, b + 5 * MIN + SEC);
        b + 5 * MIN + SEC
    }

    fn sql(&self, q: &str) {
        Connection::open(&self.db)
            .unwrap()
            .execute_batch(q)
            .unwrap();
    }

    fn count(&self, q: &str) -> i64 {
        Connection::open(&self.db)
            .unwrap()
            .query_row(q, [], |r| r.get(0))
            .unwrap()
    }

    fn titles(&self) -> Vec<(String, bool)> {
        let mut v: Vec<_> = self
            .engine
            .tasks()
            .unwrap()
            .into_iter()
            .map(|t| (t.title, t.done_at.is_some()))
            .collect();
        v.sort();
        v
    }

    fn pending(&self) -> i64 {
        store::pending(&store::open(&self.db).unwrap()).unwrap()
    }
}

fn pair(f: &Fixture, sub: &str) -> (Device, Device) {
    (
        device(f, sub, f.sign_in(sub)),
        device(f, sub, f.sign_in(sub)),
    )
}

#[test]
fn a_clean_stamp_leaves_the_database_unchanged_but_stale_edits_are_drained() {
    let f = fixture();
    let mac = device(&f, "user_ana", f.sign_in("user_ana"));
    let mut c = store::open(&mac.db).unwrap();
    store::stamp(&mut c, "user_ana").unwrap();
    let observer = Connection::open(&mac.db).unwrap();
    let version = || {
        observer
            .query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    assert_eq!(store::stamp(&mut c, "user_ana").unwrap(), 0);
    assert_eq!(version(), before);

    mac.sql("INSERT INTO sync_dirty VALUES ('task', 'missing', 'title', 1)");
    assert_eq!(store::stamp(&mut c, "user_ana").unwrap(), 0);
    assert_eq!(mac.count("SELECT COUNT(*) FROM sync_dirty"), 0);
}

#[test]
fn an_unchanged_pull_contacts_the_service_without_rewriting_clean_page_state() {
    let f = fixture();
    let mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.sync().unwrap();
    mac.sql(
        "CREATE TRIGGER reject_page_rewrite BEFORE UPDATE OF applying ON sync_state
         BEGIN SELECT RAISE(ABORT, 'unexpected page rewrite'); END;",
    );
    let report = run_cycle(&mac, &HttpTransport::new(&mac.sync), true, T0 + SEC).unwrap();
    assert!(report.contacted);
    assert_eq!((report.applied, report.pending), (0, 0));
    let c = store::open(&mac.db).unwrap();
    assert_eq!(store::last_synced(&c, "user_ana").unwrap(), Some(T0 + SEC));
}

#[test]
fn an_unchanged_page_waits_for_a_writer_and_stamps_its_edit_before_the_next_one() {
    let f = fixture();
    let mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.sql("INSERT INTO tasks (id, title, created_at) VALUES ('t', 'original', 1)");
    mac.sync().unwrap();
    let mut c = store::open(&mac.db).unwrap();
    let cursor = store::cursor(&c).unwrap();
    let mut writer = Connection::open(&mac.db).unwrap();
    let edit = writer.transaction().unwrap();
    edit.execute("UPDATE tasks SET title = 'first' WHERE id = 't'", [])
        .unwrap();
    c.busy_timeout(std::time::Duration::ZERO).unwrap();
    assert!(matches!(
        store::apply_unchanged_page(&mut c, "user_ana", cursor),
        Err(StoreError::Storage(_))
    ));
    edit.commit().unwrap();
    store::apply_unchanged_page(&mut c, "user_ana", cursor).unwrap();
    mac.sql("UPDATE tasks SET title = 'second' WHERE id = 't'");
    store::stamp(&mut c, "user_ana").unwrap();
    let ops = store::outbox(&c, "user_ana", 10).unwrap();
    assert_eq!(ops.len(), 2);
    assert_eq!(ops[0].fields["title"].v, "first");
    assert_eq!(ops[1].fields["title"].v, "second");
    assert!(ops[0].fields["title"].hlc < ops[1].fields["title"].hlc);
    assert_eq!(
        store::apply_unchanged_page(&mut c, "user_other", cursor),
        Err(StoreError::WrongAccount)
    );
}

#[test]
fn a_task_its_completion_and_finished_focus_reach_the_other_computer() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let spec = mac.engine.task_create(T0, "Write spec", Some(2)).unwrap();
    let other = mac.engine.task_create(T0, "Reply to Ben", None).unwrap();
    let end = mac.pomodoro(T0 + MIN, Some(spec.clone()));
    mac.engine.task_set_done(end, &other, true).unwrap();

    let up = mac.sync().unwrap();
    assert_eq!(
        (up.pushed, up.pending),
        (4, 0),
        "two tasks, one session, one break"
    );
    let down = win.sync().unwrap();
    assert_eq!(down.applied, 4);

    assert_eq!(
        win.titles(),
        vec![("Reply to Ben".into(), true), ("Write spec".into(), false)]
    );
    let on_mac = mac.engine.tasks().unwrap();
    let on_win = win.engine.tasks().unwrap();
    assert_eq!(on_mac, on_win, "same effort per task on both computers");
    let spec_row = on_win.iter().find(|t| t.id == spec).unwrap();
    assert_eq!((spec_row.pomodoros, spec_row.focus_ms), (1, 25 * MIN));
    assert_eq!(
        mac.engine.day_stats(end).unwrap(),
        win.engine.day_stats(end).unwrap()
    );
    assert_eq!(
        win.count("SELECT COUNT(*) FROM breaks WHERE ended_at IS NOT NULL"),
        1
    );
    assert_eq!(
        win.count("SELECT COUNT(*) FROM sessions WHERE device_id != (SELECT value FROM meta WHERE key = 'device_id')"),
        1,
        "the session keeps the device it ran on"
    );
    assert_eq!(
        win.engine.snapshot(end).unwrap().phase,
        "idle",
        "nothing changes the other timer"
    );
}

#[test]
fn a_running_focus_never_leaves_its_computer() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    mac.engine.start_focus(T0, None).unwrap();
    mac.run(T0, T0 + 10 * MIN);
    assert_eq!(mac.pending(), 0, "a running focus isn't pending");
    mac.sync().unwrap();
    let token = mac.tokens.lock().unwrap().access_token.clone();
    let held = HttpTransport::new(&mac.sync).pull(&token, 0).unwrap();
    assert!(
        held.records.is_empty(),
        "the service never receives a running focus"
    );
    win.sync().unwrap();
    assert_eq!(win.count("SELECT COUNT(*) FROM sessions"), 0);

    mac.engine.finish(T0 + 10 * MIN).unwrap();
    assert_eq!(mac.pending(), 1);
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(
        win.count("SELECT COUNT(*) FROM sessions WHERE outcome = 'partial'"),
        1
    );
    assert_eq!(
        win.engine.day_stats(T0 + 10 * MIN).unwrap().partial_ms,
        10 * MIN
    );
}

#[test]
fn failed_push_retries_leave_the_bound_outbox_unchanged() {
    let f = fixture();
    let mut d = device(&f, "user_ana", f.sign_in("user_ana"));
    d.sync().unwrap();
    for i in 0..100 {
        d.engine
            .task_create(T0, &format!("Offline {i}"), None)
            .unwrap();
    }
    let mut conn = store::open(&d.db).unwrap();
    store::stamp(&mut conn, &d.account).unwrap();
    assert!(store::epoch(&conn).unwrap().is_some());
    conn.execute("UPDATE sync_outbox SET attempts = 7", [])
        .unwrap();
    drop(conn);
    let snapshot = || {
        let conn = store::open(&d.db).unwrap();
        conn.prepare("SELECT op_id, attempts FROM sync_outbox ORDER BY seq")
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let before = snapshot();
    assert_eq!(before.len(), 100);
    for _ in 0..2 {
        let result = d.sync_via("http://127.0.0.1:9/");
        assert!(matches!(result, Err(CycleError::Offline(_))));
        assert_eq!(snapshot(), before);
    }
}

#[test]
fn offline_work_queues_and_a_replayed_upload_counts_once() {
    let f = fixture();
    let (mut win, mac) = pair(&f, "user_ana");
    let t = win.engine.task_create(T0, "Offline task", None).unwrap();
    let end = win.pomodoro(T0, Some(t.clone()));
    let end = win.pomodoro(end, Some(t.clone()));
    // Breaks also count: two sessions, two breaks, one task.
    assert_eq!(win.pending(), 5);
    let offline = win.sync_via("http://127.0.0.1:9/");
    assert!(
        matches!(offline, Err(CycleError::Offline(_))),
        "{offline:?}"
    );
    assert_eq!(win.pending(), 5, "nothing lost while offline");

    // The upload reaches the service but the acknowledgement is lost: replay the same ops.
    let ops = {
        let mut c = store::open(&win.db).unwrap();
        store::stamp(&mut c, "user_ana").unwrap();
        store::outbox(&c, "user_ana", 100).unwrap()
    };
    let http = HttpTransport::new(&win.sync);
    let token = win.tokens.lock().unwrap().access_token.clone();
    http.push(&token, "dev-win", &ops).unwrap();
    win.sync().unwrap();
    assert_eq!(win.pending(), 0);
    http.push(&token, "dev-win", &ops).unwrap();

    mac.sync().unwrap();
    assert_eq!(mac.count("SELECT COUNT(*) FROM sessions"), 2);
    assert_eq!(mac.engine.day_stats(end).unwrap().pomodoros, 2);
    let row = mac.engine.tasks().unwrap();
    assert_eq!(row[0].pomodoros, 2);
}

#[test]
fn work_committed_before_a_crash_still_uploads_after_relaunch() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let end = mac.pomodoro(T0, None);
    let db = mac.db.clone();
    drop(std::mem::replace(
        &mut mac.engine,
        Engine::open_in_memory(end).unwrap(),
    ));
    mac.engine = Engine::open(&db, end + MIN).unwrap();
    mac.engine.launch(end + MIN).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(win.engine.day_stats(end).unwrap().pomodoros, 1);
}

fn both(a: &Device, b: &Device) {
    a.sync().unwrap();
    b.sync().unwrap();
    a.sync().unwrap();
}

#[test]
fn concurrent_renames_converge_on_the_later_edit() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let id = mac.engine.task_create(T0, "Draft", None).unwrap();
    both(&mac, &win);
    mac.sql(&format!(
        "UPDATE tasks SET title = 'Mac title' WHERE id = '{id}'"
    ));
    std::thread::sleep(std::time::Duration::from_millis(20));
    win.sql(&format!(
        "UPDATE tasks SET title = 'Windows title' WHERE id = '{id}'"
    ));
    both(&mac, &win);
    assert_eq!(mac.titles(), vec![("Windows title".into(), false)]);
    assert_eq!(win.titles(), vec![("Windows title".into(), false)]);
    assert_eq!(
        mac.count("SELECT COUNT(*) FROM tasks"),
        1,
        "no duplicate task"
    );
}

#[test]
fn checking_off_on_one_computer_and_renaming_on_the_other_keeps_both() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let id = mac.engine.task_create(T0, "Draft", None).unwrap();
    both(&mac, &win);
    mac.engine.task_set_done(T0 + MIN, &id, true).unwrap();
    win.sql(&format!(
        "UPDATE tasks SET title = 'Final draft' WHERE id = '{id}'"
    ));
    both(&mac, &win);
    assert_eq!(mac.titles(), vec![("Final draft".into(), true)]);
    assert_eq!(win.titles(), vec![("Final draft".into(), true)]);
}

#[test]
fn a_delete_wins_over_completing_and_the_minutes_stay_as_untitled() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let id = mac.engine.task_create(T0, "Doomed", None).unwrap();
    let end = mac.pomodoro(T0, Some(id.clone()));
    both(&mac, &win);
    let before = mac.engine.day_stats(end).unwrap();
    win.sql(&format!("UPDATE tasks SET deleted = 1 WHERE id = '{id}'"));
    std::thread::sleep(std::time::Duration::from_millis(20));
    mac.engine.task_set_done(end, &id, true).unwrap();
    both(&mac, &win);
    assert!(mac.titles().is_empty());
    assert!(win.titles().is_empty());
    assert_eq!(
        mac.engine.day_stats(end).unwrap(),
        before,
        "totals unchanged"
    );
    assert_eq!(win.engine.day_stats(end).unwrap(), before);
}

#[test]
fn another_account_never_sees_or_receives_this_accounts_work() {
    let f = fixture();
    let mut ana = device(&f, "user_ana", f.sign_in("user_ana"));
    ana.engine.task_create(T0, "Ana's plan", None).unwrap();
    ana.sync().unwrap();
    let ben = device(&f, "user_ben", f.sign_in("user_ben"));
    ben.sync().unwrap();
    assert!(ben.titles().is_empty());

    // A profile bound to Ana refuses to sync under Ben's sign-in, and keeps its queue.
    ana.engine.task_create(T0, "Ana's second", None).unwrap();
    let as_ben = Device {
        account: "user_ben".into(),
        tokens: Mutex::new(f.sign_in("user_ben")),
        engine: Engine::open(&ana.db, T0).unwrap(),
        db: ana.db.clone(),
        current: AtomicBool::new(true),
        expire_after_db_steps: None,
        auth: ana.auth.clone(),
        sync: ana.sync.clone(),
    };
    assert_eq!(
        as_ben.sync(),
        Err(CycleError::Store(StoreError::WrongAccount))
    );
    assert_eq!(ana.pending(), 1);
    ben.sync().unwrap();
    assert!(ben.titles().is_empty());
}

#[test]
fn edits_on_a_deleted_profile_are_not_queued_for_upload() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    store::set_account_deleted(&store::open(&mac.db).unwrap()).unwrap();
    mac.engine.task_create(T0, "Local only", None).unwrap();

    assert_eq!(mac.sync(), Err(CycleError::AccountDeleted));
    assert_eq!(mac.count("SELECT COUNT(*) FROM sync_outbox"), 0);
    assert_eq!(mac.pending(), 1);
}

#[test]
fn an_account_that_expires_after_the_empty_outbox_never_starts_the_pull() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.sync().unwrap();
    mac.expire_after_db_steps = Some(AtomicU32::new(3));
    assert_eq!(mac.sync_via("http://127.0.0.1:9/"), Err(CycleError::Stale));
}

#[test]
fn an_empty_non_pull_does_not_require_a_readable_cursor() {
    let f = fixture();
    let mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.sync().unwrap();
    store::open(&mac.db)
        .unwrap()
        .execute("UPDATE sync_state SET cursor = 'broken'", [])
        .unwrap();
    let http = HttpTransport::new(&mac.sync);
    assert_eq!(
        run_cycle(&mac, &http, false, T0),
        Ok(CycleReport::default())
    );
    assert!(matches!(
        run_cycle(&mac, &http, true, T0),
        Err(CycleError::Store(_))
    ));
}

#[test]
fn a_sync_that_outlives_its_account_changes_nothing() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    mac.engine.task_create(T0, "Ana's plan", None).unwrap();
    mac.sync().unwrap();
    win.current.store(false, Ordering::SeqCst);
    assert_eq!(win.sync(), Err(CycleError::Stale));
    assert!(win.titles().is_empty());
    assert_eq!(win.count("SELECT cursor FROM sync_state"), 0);
}

#[test]
fn an_expired_access_token_is_renewed_and_the_rotated_pair_kept() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    let old = mac.tokens.lock().unwrap().clone();
    f.post("/expire", serde_json::json!({ "token": old.access_token }));
    mac.engine.task_create(T0, "After expiry", None).unwrap();
    assert_eq!(mac.sync().unwrap().pending, 0);
    let now = mac.tokens.lock().unwrap().clone();
    assert_ne!(now.access_token, old.access_token);
    assert_ne!(
        now.refresh_token, old.refresh_token,
        "Clerk rotates the refresh token"
    );
    assert_eq!(f.refreshes(), 1);
}

#[test]
fn a_revoked_sign_in_pauses_sync_and_keeps_local_work() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    let t = mac.tokens.lock().unwrap().clone();
    f.post("/expire", serde_json::json!({ "token": t.access_token }));
    f.post("/revoke", serde_json::json!({ "token": t.refresh_token }));
    mac.engine.task_create(T0, "Kept locally", None).unwrap();
    assert_eq!(mac.sync(), Err(CycleError::NeedsSignIn));
    assert_eq!(mac.titles(), vec![("Kept locally".into(), false)]);
    assert_eq!(mac.pending(), 1);
}

#[test]
fn moving_signed_out_work_into_an_account_is_complete_and_happens_once() {
    let base = std::env::temp_dir().join(format!("wt-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let local = base.join("local.db");
    let account = base.join("account.db");
    let mut l = Engine::open(&local, T0).unwrap();
    let t = l.task_create(T0, "Local task", None).unwrap();
    l.start_focus(T0, Some(t.clone())).unwrap();
    let mut at = T0;
    while at < T0 + 26 * MIN {
        at += 15 * SEC;
        l.tick(at).unwrap();
    }
    l.start_break(at).unwrap();
    drop(l);
    let mut a = Engine::open(&account, T0).unwrap();
    a.task_create(T0, "Account task", None).unwrap();

    let mut c = store::open(&account).unwrap();
    let offer = crate::account::sync::merge_offer(&local, &mut c)
        .unwrap()
        .unwrap();
    assert_eq!((offer.tasks, offer.sessions), (1, 1));
    let moved = store::move_local_into(&mut c, &local).unwrap();
    assert_eq!((moved.tasks, moved.sessions), (1, 1));
    assert_eq!(
        store::move_local_into(&mut c, &local).unwrap().tasks,
        0,
        "a retry moves nothing twice"
    );
    let tasks = a.tasks().unwrap();
    let local_task = tasks.iter().find(|x| x.id == t).unwrap();
    assert_eq!(local_task.pomodoros, 1);
    assert_eq!(
        store::pending(&c).unwrap(),
        3,
        "two tasks and the session; the break is still running"
    );
    assert!(
        crate::account::sync::merge_offer(&local, &mut c)
            .unwrap()
            .is_none()
    );
    let l = Engine::open(&local, at).unwrap();
    assert!(
        l.tasks().unwrap().is_empty(),
        "moved work leaves the signed-out profile"
    );

    let other = base.join("declined.db");
    let mut o = Engine::open(&other, T0).unwrap();
    o.task_create(T0, "Kept apart", None).unwrap();
    drop(o);
    std::fs::copy(&other, base.join("local2.db")).unwrap();
    let mut c2 = store::open(&base.join("fresh.db")).unwrap();
    assert!(
        crate::account::sync::merge_offer(&base.join("local2.db"), &mut c2)
            .unwrap()
            .is_some()
    );
    store::decline_merge(&c2).unwrap();
    assert!(
        crate::account::sync::merge_offer(&base.join("local2.db"), &mut c2)
            .unwrap()
            .is_none()
    );
}

#[test]
fn sync_urls_must_be_https_outside_local_debug_builds() {
    assert!(SyncConfig::parse(None).unwrap().is_none());
    assert!(SyncConfig::parse(Some("http://sync.example.com".into())).is_err());
    assert!(
        SyncConfig::parse(Some("https://sync.example.com".into()))
            .unwrap()
            .is_some()
    );
    assert!(
        SyncConfig::parse(Some("http://127.0.0.1:8787".into()))
            .unwrap()
            .is_some()
    );
}

#[test]
fn interleaved_task_fields_keep_their_edit_clocks_and_distinct_values() {
    let mut c = store::open(":memory:".as_ref()).unwrap();
    c.execute_batch(
        "INSERT INTO meta VALUES ('device_id', 'local');
         INSERT INTO tasks (id,title,created_at) VALUES ('a','First',1), ('b','Second',2);
         UPDATE tasks SET deleted=1 WHERE id='b';
         UPDATE sync_dirty SET changed_at=CASE record_id WHEN 'a' THEN 10 ELSE 20 END;
         UPDATE tasks SET title='Renamed' WHERE id='a';
         UPDATE sync_dirty SET changed_at=30 WHERE record_id='a' AND field='title';
         INSERT INTO water_deleted VALUES ('a');
         UPDATE sync_dirty SET changed_at=40 WHERE kind='water';
         INSERT INTO sync_dirty VALUES ('task','a','unknown',10), ('task','missing','title',15);",
    )
    .unwrap();

    assert_eq!(store::stamp(&mut c, "user_ana").unwrap(), 3);
    let ops = store::outbox(&c, "user_ana", 10).unwrap();
    assert_eq!(ops.len(), 3);
    let a = &ops[0].fields;
    let b = &ops[1].fields;
    assert_eq!(a.len(), 5);
    assert!(a["estimate"].v.is_null());
    assert_eq!(a["deleted"].v, false);
    assert_eq!(b["deleted"].v, true);
    assert_eq!(a["title"].v, "Renamed");
    assert_eq!(b["title"].v, "Second");
    assert!(a["estimate"].hlc < b["created_at"].hlc);
    assert!(b["title"].hlc < a["title"].hlc);
    assert_eq!(ops[2].kind, "water");
    assert_eq!(ops[2].fields["deleted"].v, true);
    assert_eq!(store::stamp(&mut c, "user_ana").unwrap(), 0);
    assert_eq!(store::outbox(&c, "user_ana", 10).unwrap(), ops);
}

#[test]
fn clocks_order_edits_and_survive_a_round_trip() {
    use crate::account::sync::store::Hlc;
    let a = Hlc::next(None, 1_000, "dev1");
    let b = Hlc::next(Some(&a), 900, "dev1");
    assert!(
        b > a && b.encode() > a.encode(),
        "a slow wall clock never goes backwards"
    );
    assert_eq!(Hlc::parse(&b.encode()), Some(b.clone()));
    assert!(Hlc::parse("tomorrow").is_none());
}

#[test]
fn work_saved_before_sync_existed_uploads_after_the_upgrade() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    mac.engine.task_create(T0, "Old task", None).unwrap();
    mac.pomodoro(T0, None);
    {
        let c = Connection::open(&mac.db).unwrap();
        let triggers: Vec<String> = c
            .prepare("SELECT name FROM sqlite_master WHERE type = 'trigger'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for t in triggers {
            c.execute_batch(&format!("DROP TRIGGER {t}")).unwrap();
        }
        c.execute_batch(
            "DROP TABLE sync_state; DROP TABLE sync_dirty; DROP TABLE sync_clock; DROP TABLE sync_outbox; DROP TABLE water; PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    mac.engine = Engine::open(&mac.db, T0 + HOUR).unwrap();
    assert_eq!(mac.pending(), 3, "the task, the session and the break");
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(win.titles(), vec![("Old task".into(), false)]);
    assert_eq!(win.count("SELECT COUNT(*) FROM sessions"), 1);
}

#[test]
fn an_undone_drink_is_deleted_on_the_other_computer_and_never_comes_back() {
    use work_time_core::water::WaterKind;
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    mac.engine.water_log(T0, WaterKind::Drank, None).unwrap();
    let keep = mac
        .engine
        .snapshot(T0)
        .unwrap()
        .water
        .last_drink_id
        .unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(water(&win, "drank"), 1);

    // Undo a drink before it ever syncs: no drink reaches the other computer.
    mac.engine
        .water_log(T0 + MIN, WaterKind::Drank, None)
        .unwrap();
    let early = mac
        .engine
        .snapshot(T0 + MIN)
        .unwrap()
        .water
        .last_drink_id
        .unwrap();
    mac.engine.water_undo(T0 + MIN + SEC, &early).unwrap();
    assert_eq!(water(&mac, "drank"), 1);

    // Log and sync a second drink, then undo it on this computer.
    mac.engine
        .water_log(T0 + 2 * MIN, WaterKind::Drank, None)
        .unwrap();
    let gone = mac
        .engine
        .snapshot(T0 + 2 * MIN)
        .unwrap()
        .water
        .last_drink_id
        .unwrap();
    assert_ne!(gone, keep);
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(water(&win, "drank"), 2);
    assert_eq!(
        win.count(&format!("SELECT COUNT(*) FROM water WHERE id = '{gone}'")),
        1
    );
    mac.engine.water_undo(T0 + 2 * MIN + SEC, &gone).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(water(&mac, "drank"), 1);
    assert_eq!(
        water(&win, "drank"),
        1,
        "the tombstone removes the undone drink"
    );
    assert_eq!(
        win.count(&format!("SELECT COUNT(*) FROM water WHERE id = '{gone}'")),
        0
    );
    assert_eq!(
        win.count(&format!("SELECT COUNT(*) FROM water WHERE id = '{keep}'")),
        1
    );

    // A device that has never seen the drink pulls core and tombstone together: it never adds it.
    mac.engine
        .water_log(T0 + 5 * MIN, WaterKind::Drank, None)
        .unwrap();
    let unseen = mac
        .engine
        .snapshot(T0 + 5 * MIN)
        .unwrap()
        .water
        .last_drink_id
        .unwrap();
    mac.sync().unwrap();
    mac.engine.water_undo(T0 + 5 * MIN + SEC, &unseen).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(water(&win, "drank"), 1);
    assert_eq!(
        win.count(&format!("SELECT COUNT(*) FROM water WHERE id = '{unseen}'")),
        0
    );

    // Syncing again never revives it, and another account sees nothing.
    mac.sync().unwrap();
    win.sync().unwrap();
    let ben = device(&f, "user_ben", f.sign_in("user_ben"));
    ben.sync().unwrap();
    assert_eq!(water(&mac, "drank"), 1);
    assert_eq!(water(&win, "drank"), 1);
    assert_eq!(water(&ben, "drank"), 0);
    assert_eq!(
        ben.count(&format!("SELECT COUNT(*) FROM water WHERE id = '{gone}'")),
        0
    );
}

#[test]
fn extra_focus_minutes_survive_moving_into_the_account_and_syncing() {
    let f = fixture();
    let (mac, win) = pair(&f, "user_ana");
    let local = mac.db.with_file_name("local.db");
    let mut l = Engine::open(&local, T0).unwrap();
    let t = l.task_create(T0, "Signed-out task", None).unwrap();
    l.start_focus(T0, Some(t.clone())).unwrap();
    let mut at = T0;
    while at < T0 + 30 * MIN {
        at += 15 * SEC;
        l.tick(at).unwrap();
    }
    l.start_break(at).unwrap();
    let gap = l.snapshot(at).unwrap().gap_edit.unwrap().gap_id;
    l.set_extra_focus(&gap, 5).unwrap();
    let before = l.tasks().unwrap()[0].focus_ms;
    assert_eq!(before, 30 * MIN);
    drop(l);

    let mut c = store::open(&mac.db).unwrap();
    store::move_local_into(&mut c, &local).unwrap();
    drop(c);
    mac.sync().unwrap();
    win.sync().unwrap();
    let on_win = win.engine.tasks().unwrap();
    assert_eq!(on_win.len(), 1);
    assert_eq!(on_win[0].focus_ms, before, "the 5 extra minutes arrive too");
    assert_eq!(mac.engine.tasks().unwrap()[0].focus_ms, before);
}

#[test]
fn a_page_that_fails_to_store_is_rolled_back_whole_and_retried() {
    use crate::account::sync::store::{FieldValue, Record};
    use std::collections::BTreeMap;
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.pomodoro(T0, None);
    let taken_gap: String = Connection::open(&mac.db)
        .unwrap()
        .query_row("SELECT id FROM gaps", [], |r| r.get(0))
        .unwrap();
    let h = |n: i64| format!("{:013}-0000-other", T0 + n);
    let field = |v: serde_json::Value, n| FieldValue { v, hlc: h(n) };
    let task = Record {
        seq: 1,
        kind: "task".into(),
        id: "task-remote".into(),
        fields: BTreeMap::from([
            ("title".into(), field(serde_json::json!("Remote"), 1)),
            ("created_at".into(), field(serde_json::json!(T0), 1)),
        ]),
    };
    let clash = Record {
        seq: 2,
        kind: "session".into(),
        id: "session-remote".into(),
        fields: BTreeMap::from([(
            "core".into(),
            field(
                serde_json::json!({
                    "deviceId": "other", "category": "General", "startedAt": T0, "endedAt": T0 + 25 * MIN,
                    "outcome": "completed", "creditedAt": T0 + 25 * MIN, "creditDay": "2026-12-14",
                    "segments": [], "gap": { "id": taken_gap, "start": T0 + 25 * MIN, "end": null }
                }),
                2,
            ),
        )]),
    };
    let mut c = store::open(&mac.db).unwrap();
    let r = store::apply_page(&mut c, "user_ana", &[task, clash], 2);
    assert!(matches!(r, Err(StoreError::Storage(_))), "{r:?}");
    assert_eq!(
        store::cursor(&c).unwrap(),
        0,
        "the cursor stays, so the page is retried"
    );
    assert_eq!(
        mac.count("SELECT COUNT(*) FROM tasks WHERE id = 'task-remote'"),
        0
    );
}

fn water(d: &Device, kind: &str) -> i64 {
    d.count(&format!("SELECT COUNT(*) FROM water WHERE kind = '{kind}'"))
}

#[test]
fn water_logs_reach_the_other_computer_once_and_nudges_stay_home() {
    use work_time_core::water::WaterKind;
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let b = T0 + 26 * MIN;
    mac.engine.start_focus(T0, None).unwrap();
    mac.run(T0, b);
    mac.engine.start_break(b).unwrap();
    let nudge: String = Connection::open(&mac.db)
        .unwrap()
        .query_row(
            "SELECT id FROM water WHERE kind = 'nudge' AND answer IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    mac.engine
        .water_log(b + MIN, WaterKind::Skip, Some(&nudge))
        .unwrap();
    mac.engine
        .water_log(b + 2 * MIN, WaterKind::Skip, Some(&nudge))
        .unwrap();
    mac.run(b, b + 5 * MIN + SEC);
    mac.engine
        .water_log(b + 6 * MIN, WaterKind::Drank, None)
        .unwrap();
    mac.engine
        .water_log(b + 7 * MIN, WaterKind::Drank, None)
        .unwrap();
    assert_eq!(water(&mac, "nudge"), 1, "the break brought one nudge");
    assert_eq!(water(&mac, "skip"), 1, "a replayed card answer counts once");

    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(water(&win, "drank"), 2);
    assert_eq!(water(&win, "skip"), 1);
    assert_eq!(water(&win, "nudge"), 0, "a nudge never leaves its computer");
    assert_eq!(win.pending(), 0, "pulled logs are not uploaded back");

    mac.sync().unwrap();
    win.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(water(&win, "drank"), 2, "syncing again logs nothing twice");
    assert_eq!(water(&mac, "drank"), 2);

    let ben = device(&f, "user_ben", f.sign_in("user_ben"));
    ben.sync().unwrap();
    assert_eq!(
        water(&ben, "drank"),
        0,
        "another account sees none of these drinks"
    );
}

#[test]
fn water_logged_before_water_sync_existed_uploads_after_the_upgrade() {
    use work_time_core::water::WaterKind;
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    mac.engine.water_log(T0, WaterKind::Drank, None).unwrap();
    mac.engine
        .water_log(T0 + MIN, WaterKind::Drank, None)
        .unwrap();
    mac.sql(
        "DROP TRIGGER sync_water_insert; DELETE FROM sync_dirty WHERE kind = 'water'; PRAGMA user_version = 3;",
    );
    assert_eq!(mac.pending(), 2, "the upgrade queues both earlier drinks");
    mac.engine = Engine::open(&mac.db, T0 + HOUR).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(water(&win, "drank"), 2);
}

#[test]
fn signed_out_drinks_alone_are_offered_and_move_into_the_account_once() {
    use work_time_core::water::WaterKind;
    let base = std::env::temp_dir().join(format!("wt-merge-water-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let local = base.join("local.db");
    let account = base.join("account.db");
    let mut l = Engine::open(&local, T0).unwrap();
    l.water_log(T0, WaterKind::Drank, None).unwrap();
    drop(l);
    drop(Engine::open(&account, T0).unwrap());
    let mut c = store::open(&account).unwrap();
    let offer = crate::account::sync::merge_offer(&local, &mut c)
        .unwrap()
        .expect("a drink alone is offered for moving");
    assert_eq!((offer.tasks, offer.sessions, offer.drinks), (0, 0, 1));
    let moved = store::move_local_into(&mut c, &local).unwrap();
    assert_eq!(moved.drinks, 1);
    assert_eq!(
        store::move_local_into(&mut c, &local).unwrap().drinks,
        0,
        "a retry moves nothing twice"
    );
    let count = |p: &PathBuf| {
        Connection::open(p)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM water WHERE kind = 'drank'", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
    };
    assert_eq!(count(&account), 1, "the drink moved once");
    assert_eq!(count(&local), 0, "and left the signed-out profile");
    assert_eq!(store::pending(&c).unwrap(), 1, "the drink uploads");
    assert!(
        crate::account::sync::merge_offer(&local, &mut c)
            .unwrap()
            .is_none()
    );
}

#[test]
fn renames_and_deletes_made_offline_reach_the_other_computer_once() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let keep = mac.engine.task_create(T0, "Draft", None).unwrap();
    let gone = mac.engine.task_create(T0, "Doomed", None).unwrap();
    let end = mac.pomodoro(T0, Some(gone.clone()));
    both(&mac, &win);
    let before = win.engine.day_stats(end).unwrap();
    assert_eq!(before.pomodoros, 1);

    mac.engine.task_rename(&keep, "Tulis laporan").unwrap();
    mac.engine.task_delete(&gone).unwrap();
    assert_eq!(mac.pending(), 2, "one change per to-do");
    let offline = mac.sync_via("http://127.0.0.1:9/");
    assert!(
        matches!(offline, Err(CycleError::Offline(_))),
        "{offline:?}"
    );
    assert_eq!(mac.pending(), 2, "nothing lost while offline");

    both(&mac, &win);
    assert_eq!(mac.pending(), 0);
    assert_eq!(win.titles(), vec![("Tulis laporan".into(), false)]);
    assert_eq!(mac.titles(), win.titles());
    assert_eq!(
        win.engine.day_stats(end).unwrap(),
        before,
        "the deleted to-do's Pomodoro and minutes stay"
    );
    both(&mac, &win);
    assert_eq!(win.count("SELECT COUNT(*) FROM tasks"), 2, "no duplicates");
    assert_eq!(win.count("SELECT COUNT(*) FROM sessions"), 1);
}
// --- History edits sync as versioned fields (US-110, US-120, P15, P17) ---

fn text(d: &Device, q: &str) -> String {
    Connection::open(&d.db)
        .unwrap()
        .query_row(q, [], |r| r.get(0))
        .unwrap()
}

fn task_of(d: &Device, id: &str) -> work_time_core::model::TaskView {
    d.engine
        .tasks()
        .unwrap()
        .into_iter()
        .find(|t| t.id == id)
        .unwrap()
}

#[test]
fn a_link_on_one_computer_and_a_category_on_the_other_both_survive() {
    let f = fixture();
    let (mut mac, mut win) = pair(&f, "user_ana");
    let spec = mac.engine.task_create(T0, "Write spec", None).unwrap();
    let end = mac.pomodoro(T0 + MIN, None);
    both(&mac, &win);
    let session = text(&mac, "SELECT id FROM sessions WHERE outcome = 'completed'");
    let before = mac.engine.day_stats(end).unwrap();

    mac.engine.link_session(&session, Some(&spec)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    win.engine.set_session_category(&session, "Study").unwrap();
    both(&mac, &win);

    for d in [&mac, &win] {
        assert_eq!(
            text(
                d,
                &format!(
                    "SELECT COALESCE(task_id, 'none') FROM segments WHERE session_id = '{session}' LIMIT 1"
                )
            ),
            spec,
            "the link survived"
        );
        assert_eq!(
            d.count(&format!(
                "SELECT COUNT(*) FROM segments WHERE session_id = '{session}' AND task_id IS NOT '{spec}'"
            )),
            0,
            "every segment belongs to the to-do"
        );
        assert_eq!(
            text(
                d,
                &format!("SELECT category FROM sessions WHERE id = '{session}'")
            ),
            "Study",
            "the category survived"
        );
        assert_eq!(
            d.count("SELECT COUNT(*) FROM sessions"),
            1,
            "no duplicate session"
        );
        assert_eq!(
            d.engine.day_stats(end).unwrap(),
            before,
            "the day never changes"
        );
    }
    assert_eq!(mac.engine.tasks().unwrap(), win.engine.tasks().unwrap());
    let t = task_of(&mac, &spec);
    assert_eq!((t.pomodoros, t.focus_ms), (1, 25 * MIN));
}

#[test]
fn a_later_snapshot_from_the_other_computer_never_undoes_a_local_link() {
    let f = fixture();
    let (mut mac, mut win) = pair(&f, "user_ana");
    let spec = mac.engine.task_create(T0, "Write spec", None).unwrap();
    // The focus completes on Windows and its Outside cycle stays open.
    win.engine.start_focus(T0 + MIN, None).unwrap();
    win.run(T0 + MIN, T0 + 26 * MIN + SEC);
    both(&mac, &win);
    let session = text(&win, "SELECT id FROM sessions WHERE outcome = 'completed'");
    assert_eq!(
        mac.count(&format!(
            "SELECT COUNT(*) FROM gaps WHERE session_id = '{session}' AND end IS NULL"
        )),
        1,
        "the Mac holds the same open gap"
    );

    // The Mac links it and uploads; Windows takes the link.
    mac.engine.link_session(&session, Some(&spec)).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(
        text(
            &win,
            &format!(
                "SELECT COALESCE(task_id, 'none') FROM segments WHERE session_id = '{session}'"
            )
        ),
        spec
    );

    // Windows closes the gap: its snapshot is newer than the Mac's link.
    std::thread::sleep(std::time::Duration::from_millis(20));
    win.engine.start_break(T0 + 40 * MIN).unwrap();
    win.sync().unwrap();
    mac.sync().unwrap();

    for d in [&mac, &win] {
        assert_eq!(
            text(
                d,
                &format!(
                    "SELECT COALESCE(task_id, 'none') FROM segments WHERE session_id = '{session}'"
                )
            ),
            spec,
            "the link survives the newer snapshot"
        );
        assert_eq!(
            d.count(&format!(
                "SELECT COUNT(*) FROM segments WHERE session_id = '{session}'"
            )),
            1
        );
        assert_eq!(
            d.count(&format!(
                "SELECT COUNT(*) FROM gaps WHERE session_id = '{session}' AND end IS NOT NULL"
            )),
            1,
            "the gap end arrived"
        );
    }
    assert_eq!(mac.engine.tasks().unwrap(), win.engine.tasks().unwrap());
    let t = task_of(&mac, &spec);
    assert_eq!((t.pomodoros, t.focus_ms), (1, 25 * MIN));
}

#[test]
fn a_link_to_a_to_do_this_computer_deleted_is_applied_as_untitled() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let doomed = mac.engine.task_create(T0, "Doomed", None).unwrap();
    let end = mac.pomodoro(T0 + MIN, None);
    both(&mac, &win);
    let session = text(&mac, "SELECT id FROM sessions WHERE outcome = 'completed'");
    let before = mac.engine.day_stats(end).unwrap();

    // Windows deletes the to-do; the Mac, which has not pulled the delete yet, links to it.
    win.sql(&format!(
        "UPDATE tasks SET deleted = 1 WHERE id = '{doomed}'"
    ));
    win.sync().unwrap();
    mac.engine.link_session(&session, Some(&doomed)).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();

    assert_eq!(
        win.count(&format!(
            "SELECT COUNT(*) FROM segments WHERE session_id = '{session}' AND task_id IS NOT NULL"
        )),
        0,
        "a delete beats a concurrent link: the session stays untitled here"
    );
    assert!(win.titles().is_empty());
    assert_eq!(win.engine.day_stats(end).unwrap(), before);
    assert_eq!(win.count("SELECT COUNT(*) FROM sessions"), 1);

    // The Mac pulls the delete: the to-do is gone from its ledger and the day is unchanged.
    mac.sync().unwrap();
    assert!(mac.titles().is_empty());
    assert_eq!(mac.engine.day_stats(end).unwrap(), before);

    // The Mac made the link, so its segments still point at the deleted to-do. History reads that
    // as untitled, exactly as Windows does, and both computers show the same entry.
    let day = work_time_core::engine::local_day(end);
    let entry = |d: &Device| {
        let week = d.engine.history(&day, end).unwrap();
        let e = week
            .selected
            .entries
            .into_iter()
            .find(|e| e.id == session)
            .expect("the finished focus is on this day");
        (e.task_id, e.task_title)
    };
    assert_eq!(
        entry(&mac),
        (None, None),
        "the Mac reads the session as untitled"
    );
    assert_eq!(
        entry(&win),
        (None, None),
        "Windows reads the session as untitled"
    );
    assert_eq!(
        mac.engine.day_stats(end).unwrap(),
        win.engine.day_stats(end).unwrap()
    );
}

#[test]
fn history_edits_reach_the_other_computer_once() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let spec = mac.engine.task_create(T0, "Write spec", None).unwrap();
    let end = mac.pomodoro(T0 + MIN, None);
    let session = text(&mac, "SELECT id FROM sessions WHERE outcome = 'completed'");
    let gap = text(&mac, "SELECT id FROM gaps");
    mac.engine.link_session(&session, Some(&spec)).unwrap();
    mac.engine.set_session_category(&session, "Study").unwrap();
    mac.engine.set_extra_focus(&gap, 1).unwrap();

    // Queue the edits, upload them, then replay the very same operations.
    let ops = {
        let mut c = store::open(&mac.db).unwrap();
        store::stamp(&mut c, "user_ana").unwrap();
        store::outbox(&c, "user_ana", 100).unwrap()
    };
    mac.sync().unwrap();
    let http = HttpTransport::new(&mac.sync);
    let token = mac.tokens.lock().unwrap().access_token.clone();
    http.push(&token, "dev-mac", &ops).unwrap();
    win.sync().unwrap();
    win.sync().unwrap();

    assert_eq!(win.count("SELECT COUNT(*) FROM sessions"), 1, "one session");
    assert_eq!(
        win.count("SELECT COUNT(*) FROM breaks WHERE ended_at IS NOT NULL"),
        1
    );
    assert_eq!(
        text(
            &win,
            &format!("SELECT category FROM sessions WHERE id = '{session}'")
        ),
        "Study"
    );
    assert_eq!(
        win.count(&format!("SELECT extra_min FROM gaps WHERE id = '{gap}'")),
        1
    );
    assert_eq!(
        win.count(&format!(
            "SELECT COUNT(*) FROM segments WHERE session_id = '{session}' AND task_id IS NOT '{spec}'"
        )),
        0
    );
    let t = task_of(&win, &spec);
    assert_eq!((t.pomodoros, t.focus_ms), (1, 26 * MIN));
    assert_eq!(
        mac.engine.day_stats(end).unwrap(),
        win.engine.day_stats(end).unwrap()
    );
    assert_eq!(
        win.engine.day_stats(end).unwrap().pomodoros,
        1,
        "still one Pomodoro"
    );
    assert_eq!(win.pending(), 0);
}

#[test]
fn a_running_focus_keeps_its_category_and_link_until_it_finishes() {
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let spec = mac.engine.task_create(T0, "Write spec", None).unwrap();
    mac.engine.start_focus(T0 + MIN, None).unwrap();
    mac.run(T0 + MIN, T0 + 11 * MIN);
    let session = text(&mac, "SELECT id FROM sessions WHERE outcome = 'running'");
    mac.engine.set_session_category(&session, "Study").unwrap();
    mac.engine.link_run(T0 + 11 * MIN, spec.clone()).unwrap();
    assert_eq!(mac.pending(), 1, "only the to-do is pending");
    mac.sync().unwrap();
    let token = mac.tokens.lock().unwrap().access_token.clone();
    let held = HttpTransport::new(&mac.sync).pull(&token, 0).unwrap();
    assert!(
        held.records.iter().all(|r| r.id != session),
        "a running focus never leaves the computer"
    );

    mac.run(T0 + 11 * MIN, T0 + 27 * MIN + SEC);
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(
        text(
            &win,
            &format!("SELECT category FROM sessions WHERE id = '{session}'")
        ),
        "Study"
    );
    assert_eq!(
        text(
            &win,
            &format!(
                "SELECT COALESCE(task_id, 'none') FROM segments WHERE session_id = '{session}'"
            )
        ),
        spec
    );
    assert_eq!(win.count("SELECT COUNT(*) FROM sessions"), 1);
    assert_eq!(task_of(&win, &spec).pomodoros, 1);
}

// --- Start fresh: archive and restore sync as one field (NAU-353) ---

#[test]
fn archiving_on_one_computer_hides_the_to_do_on_the_other_and_a_later_restore_wins() {
    let f = fixture();
    let (mut mac, mut win) = pair(&f, "user_ana");
    let yesterday = T0 - 24 * HOUR;
    let old = mac
        .engine
        .task_create(yesterday, "Old plan", Some(2))
        .unwrap();
    let kept = mac.engine.task_create(T0, "Today plan", None).unwrap();
    mac.pomodoro(yesterday + MIN, Some(old.clone()));
    both(&mac, &win);
    let effort = task_of(&win, &old);

    let moved = mac
        .engine
        .tasks_archive(T0 + MIN, std::slice::from_ref(&old))
        .unwrap();
    assert_eq!(moved, vec![old.clone()]);
    both(&mac, &win);
    let on_win = win.engine.snapshot(T0 + 2 * MIN).unwrap();
    assert_eq!(
        on_win
            .tasks
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>(),
        vec![kept.clone()]
    );
    assert_eq!(
        on_win.archived,
        vec![TaskView {
            archived_at: Some(T0 + MIN),
            ..effort.clone()
        }],
        "kept effort and the archive time on the other computer"
    );

    std::thread::sleep(std::time::Duration::from_millis(20));
    win.engine
        .tasks_restore(std::slice::from_ref(&old))
        .unwrap();
    both(&mac, &win);
    assert_eq!(task_of(&mac, &old), effort, "restored with the same effort");
    assert!(mac.engine.archived_tasks().unwrap().is_empty());
    assert_eq!(mac.count("SELECT COUNT(*) FROM tasks WHERE deleted = 1"), 0);
}

#[test]
fn an_archived_signed_out_to_do_stays_archived_after_moving_into_the_account() {
    let base = std::env::temp_dir().join(format!("wt-merge-archive-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let local = base.join("local.db");
    let account = base.join("account.db");
    let mut l = Engine::open(&local, T0).unwrap();
    let t = l
        .task_create(T0 - 24 * HOUR, "Archived locally", None)
        .unwrap();
    l.tasks_archive(T0, std::slice::from_ref(&t)).unwrap();
    drop(l);
    let a = Engine::open(&account, T0).unwrap();
    let mut c = store::open(&account).unwrap();
    store::move_local_into(&mut c, &local).unwrap();
    assert!(a.tasks().unwrap().is_empty());
    assert_eq!(
        a.archived_tasks()
            .unwrap()
            .iter()
            .map(|x| x.id.clone())
            .collect::<Vec<_>>(),
        vec![t.clone()]
    );
    assert_eq!(
        c.query_row(
            "SELECT COUNT(*) FROM sync_dirty WHERE record_id = ?1 AND field = 'archived_at'",
            [&t],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1,
        "the archive uploads with the moved to-do"
    );
}

#[test]
fn a_drink_amount_reaches_the_other_computer_and_a_removal_and_undo_follow_it() {
    use work_time_core::water::{DrinkInput, WaterKind};
    let f = fixture();
    let (mut mac, win) = pair(&f, "user_ana");
    let mug = DrinkInput {
        serving_id: Some("mug".into()),
        ..DrinkInput::default()
    };
    mac.engine
        .water_drink(T0, WaterKind::Drank, None, &mug)
        .unwrap();
    mac.engine
        .water_log(T0 + MIN, WaterKind::Drank, None)
        .unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(
        win.count("SELECT COALESCE(SUM(ml), 0) FROM water WHERE kind = 'drank'"),
        600
    );
    assert_eq!(
        win.count("SELECT COUNT(*) FROM water WHERE ml = 350 AND name = 'Mug'"),
        1
    );

    // Remove the mug (not the latest drink), then Undo: the other computer ends with the same
    // two drinks, the restored one under a new id at its original time.
    let mug_id: String = Connection::open(&mac.db)
        .unwrap()
        .query_row("SELECT id FROM water WHERE ml = 350", [], |r| r.get(0))
        .unwrap();
    mac.engine.water_remove(T0 + 2 * MIN, &mug_id).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(
        win.count(&format!("SELECT COUNT(*) FROM water WHERE id = '{mug_id}'")),
        0,
        "the removal reaches the other computer"
    );
    assert_eq!(water(&win, "drank"), 1);
    mac.engine.water_restore(T0 + 3 * MIN, &mug_id).unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(
        win.count(&format!(
            "SELECT COUNT(*) FROM water WHERE ml = 350 AND name = 'Mug' AND at = {T0} AND id != '{mug_id}'"
        )),
        1,
        "Undo brings it back everywhere"
    );
    assert_eq!(water(&win, "drank"), 2);
    assert_eq!(water(&mac, "drank"), 2);
}
