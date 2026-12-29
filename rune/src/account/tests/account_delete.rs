//! Account deletion (US-130/131) against the real sync service and a local fake Clerk: the
//! service forgets the account, and no computer that still holds its data can upload it again.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::account::auth::{self, AuthConfig, AuthError, Tokens};
use crate::account::sync::store::{self, StoreResult};
use crate::account::sync::{
    CycleError, CycleReport, Host, HttpTransport, SyncConfig, delete_account, run_cycle,
};
use rusqlite::Connection;
use work_time_core::engine::Engine;

// 2026-12-14 09:00:00 UTC
const T0: i64 = 1_797_238_800_000;

/// Wall-clock now, used to create a profile the service will see as newer than a deletion
/// that just happened.
fn after_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
        + 60_000
}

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
        Some(store::open(&self.db).and_then(|mut c| f(&mut c)))
    }
}

fn device(f: &Fixture, account: &str, tokens: Tokens) -> Device {
    device_at(f, account, tokens, T0)
}

/// `created` is when this computer's profile was made; the service refuses to let a profile
/// older than a deletion upload its work into the generation that followed it.
fn device_at(f: &Fixture, account: &str, tokens: Tokens, created: i64) -> Device {
    let dir = std::env::temp_dir().join(format!(
        "wt-sync-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("work-time.db");
    Device {
        engine: Engine::open(&db, created).unwrap(),
        db,
        account: account.into(),
        tokens: Mutex::new(tokens),
        current: AtomicBool::new(true),
        auth: AuthConfig::parse(Some(f.issuer.clone()), Some("client_test".into()), None).unwrap(),
        sync: SyncConfig::parse(Some(f.sync.clone())).unwrap().unwrap(),
    }
}

impl Device {
    fn sync(&self) -> Result<CycleReport, CycleError> {
        run_cycle(self, &HttpTransport::new(&self.sync), true, T0)
    }

    fn delete(&self) -> Result<i64, CycleError> {
        delete_account(self, &HttpTransport::new(&self.sync), T0)
    }

    fn sync_via(&self, url: &str) -> Result<CycleReport, CycleError> {
        let cfg = SyncConfig::parse(Some(url.into())).unwrap().unwrap();
        run_cycle(self, &HttpTransport::new(&cfg), true, T0)
    }

    fn delete_via(&self, url: &str) -> Result<i64, CycleError> {
        let cfg = SyncConfig::parse(Some(url.into())).unwrap().unwrap();
        delete_account(self, &HttpTransport::new(&cfg), T0)
    }

    fn token(&self) -> String {
        self.tokens.lock().unwrap().access_token.clone()
    }

    fn device_id(&self) -> String {
        let c = store::open(&self.db).unwrap();
        c.query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
            r.get(0)
        })
        .unwrap()
    }

    /// Queues this computer's local edits and hands back the operations, without sending them.
    fn queued(&self) -> Vec<crate::account::sync::store::Op> {
        let mut c = store::open(&self.db).unwrap();
        store::stamp(&mut c, &self.account).unwrap();
        store::outbox(&c, &self.account, 100).unwrap()
    }

    fn titles(&self) -> Vec<String> {
        let mut v: Vec<_> = self
            .engine
            .tasks()
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        v.sort();
        v
    }

    fn add(&mut self, title: &str) {
        self.engine.task_create(T0, title, None).unwrap();
    }
}

#[test]
fn deleting_the_account_empties_it_and_a_stale_computer_cannot_upload_it_again() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    let mut win = device(&f, "user_ana", f.sign_in("user_ana"));
    let mut ben = device(&f, "user_ben", f.sign_in("user_ben"));
    mac.add("Write spec");
    mac.sync().unwrap();
    win.sync().unwrap();
    assert_eq!(win.titles(), vec!["Write spec"]);
    ben.add("Ben's plan");
    ben.sync().unwrap();

    // Windows works offline while the Mac deletes the account.
    win.add("Offline notes");
    assert_eq!(mac.delete(), Ok(1));

    assert_eq!(win.sync(), Err(CycleError::AccountDeleted));
    assert_eq!(
        win.sync(),
        Err(CycleError::AccountDeleted),
        "a retry is refused too"
    );
    assert_eq!(
        win.titles(),
        vec!["Offline notes", "Write spec"],
        "the stale computer keeps its own copy"
    );

    let fresh = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    fresh.sync().unwrap();
    assert!(
        fresh.titles().is_empty(),
        "nothing came back: {:?}",
        fresh.titles()
    );

    let ben2 = device(&f, "user_ben", f.sign_in("user_ben"));
    ben2.sync().unwrap();
    assert_eq!(
        ben2.titles(),
        vec!["Ben's plan"],
        "other accounts are untouched"
    );
}

#[test]
fn a_retried_delete_succeeds_once_and_a_new_computer_starts_fresh() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("Write spec");
    mac.sync().unwrap();
    assert_eq!(mac.delete(), Ok(1));
    assert_eq!(
        mac.delete(),
        Ok(1),
        "a lost response retried with the same request"
    );

    let mut fresh = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    fresh.add("New start");
    fresh.sync().unwrap();
    let other = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    other.sync().unwrap();
    assert_eq!(other.titles(), vec!["New start"]);
    let epoch = store::open(&fresh.db)
        .and_then(|c| store::epoch(&c))
        .unwrap();
    assert_eq!(epoch, Some(1));
}

#[test]
fn an_unreachable_service_deletes_nothing_anywhere() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("Write spec");
    mac.sync().unwrap();
    let mut down = device(&f, "user_ana", f.sign_in("user_ana"));
    down.db = mac.db.clone();
    down.sync = SyncConfig::parse(Some("http://127.0.0.1:9/".into()))
        .unwrap()
        .unwrap();
    assert!(matches!(down.delete(), Err(CycleError::Offline(_))));
    assert_eq!(mac.titles(), vec!["Write spec"]);
    let other = device(&f, "user_ana", f.sign_in("user_ana"));
    other.sync().unwrap();
    assert_eq!(other.titles(), vec!["Write spec"], "server data stays");
    mac.sync().unwrap();
}

#[test]
fn an_expired_token_is_renewed_once_before_deleting() {
    let f = fixture();
    let tokens = f.sign_in("user_ana");
    let mut mac = device(&f, "user_ana", tokens.clone());
    mac.add("Write spec");
    mac.sync().unwrap();
    f.post(
        "/expire",
        serde_json::json!({ "token": tokens.access_token }),
    );
    assert_eq!(mac.delete(), Ok(1));
    assert_eq!(f.refreshes(), 1);
}

/// A local HTTP server that answers every request with one canned reply, or with none at all.
/// Used to inject the answers a real service never gives on the tested paths.
struct Stub {
    url: String,
    stop: Arc<AtomicBool>,
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn stub(status: &str, content_type: &str, body: &str) -> Stub {
    serve(Some((
        status.to_string(),
        content_type.to_string(),
        body.to_string(),
    )))
}

/// Reads the whole request, then closes the connection without answering.
fn silent_stub() -> Stub {
    serve(None)
}

fn serve(reply: Option<(String, String, String)>) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "http://127.0.0.1:{}/",
        listener.local_addr().unwrap().port()
    );
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if flag.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut conn) = conn else { continue };
            let _ = conn.set_read_timeout(Some(Duration::from_millis(500)));
            let mut data: Vec<u8> = Vec::new();
            let mut buf = [0u8; 2048];
            loop {
                match conn.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        data.extend_from_slice(&buf[..n]);
                        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&data[..end]).to_ascii_lowercase();
                            let len = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:"))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            if data.len() >= end + 4 + len {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            if let Some((status, content_type, body)) = &reply {
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = conn.write_all(response.as_bytes());
                let _ = conn.flush();
            }
        }
    });
    Stub { url, stop }
}

/// NAU-154 round 1 (H1): the epoch is bound before anything is uploaded, so a first upload
/// whose reply was lost can't be replayed into the generation that followed a deletion, and a
/// profile older than the deletion never adopts the new epoch.
#[test]
fn a_lost_first_reply_never_uploads_old_work_into_a_new_generation() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("Written before the delete");

    // The first upload goes out and its reply never reaches this computer.
    let ops = mac.queued();
    let http = HttpTransport::new(&mac.sync);
    assert_eq!(
        http.push(&mac.token(), &mac.device_id(), &ops)
            .unwrap()
            .len(),
        1
    );

    // Another computer deletes the account meanwhile.
    let win = device(&f, "user_ana", f.sign_in("user_ana"));
    assert_eq!(
        http.delete_account(&win.token(), Some(0), "rq-other")
            .unwrap(),
        1
    );

    assert_eq!(mac.sync(), Err(CycleError::AccountDeleted));
    assert_eq!(
        mac.titles(),
        vec!["Written before the delete"],
        "the computer that never saw the reply keeps its own copy"
    );

    // A profile made after the deletion may bind the new epoch and sync its own new work.
    let mut fresh = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    fresh.add("New start");
    fresh.sync().unwrap();
    let other = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    other.sync().unwrap();
    assert_eq!(
        other.titles(),
        vec!["New start"],
        "only work made after the deletion is on the service"
    );
}

/// NAU-154 round 1 (H3): only the service's own deletion answer, naming a newer generation,
/// lets a computer treat the account as deleted.
#[test]
fn an_answer_that_is_not_the_services_deletion_never_removes_the_local_copy() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("Keep me");
    mac.sync().unwrap();

    let retired = stub(
        "410 Gone",
        "text/html",
        "<html><body>no such route</body></html>",
    );
    assert_eq!(
        mac.sync_via(&retired.url),
        Err(CycleError::Rejected("HTTP 410".into())),
        "a 410 that isn't the service's deletion answer"
    );
    assert_eq!(
        mac.delete_via(&retired.url),
        Err(CycleError::Rejected("HTTP 410".into()))
    );

    let stale = stub(
        "410 Gone",
        "application/json",
        r#"{"error":"account deleted","epoch":0}"#,
    );
    assert_eq!(
        mac.sync_via(&stale.url),
        Err(CycleError::Rejected("unexpected deletion answer".into())),
        "a deletion answer that doesn't name a newer generation"
    );
    assert_eq!(mac.titles(), vec!["Keep me"]);
}

/// NAU-154 round 1 (M1): an answer that never arrived says the deletion is unconfirmed, not
/// that nothing was deleted; only a request that never left this computer says that.
#[test]
fn a_delete_whose_answer_was_lost_is_reported_as_unconfirmed() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("Keep me");
    mac.sync().unwrap();

    for (name, s) in [
        (
            "a server error",
            stub(
                "500 Internal Server Error",
                "application/json",
                r#"{"error":"boom"}"#,
            ),
        ),
        (
            "an answer that can't be read",
            stub("200 OK", "application/json", "not json"),
        ),
        ("a connection that closed", silent_stub()),
    ] {
        let err = mac.delete_via(&s.url).unwrap_err();
        assert!(
            format!("{err:?}").starts_with("Unconfirmed"),
            "{name} must be unconfirmed: {err:?}"
        );
    }

    let token_check = stub(
        "503 Service Unavailable",
        "application/json",
        r#"{"error":"unavailable"}"#,
    );
    let err = mac.delete_via(&token_check.url).unwrap_err();
    assert!(
        matches!(err, CycleError::Offline(_)),
        "the service refused before it touched the account: {err:?}"
    );

    let refused = mac.delete_via("http://127.0.0.1:9/").unwrap_err();
    assert!(
        matches!(refused, CycleError::Offline(_)),
        "a request that never left this computer: {refused:?}"
    );
    assert_eq!(mac.titles(), vec!["Keep me"]);
}

/// NAU-154 round 1 (M2): once this profile learned the account was deleted, nothing it does
/// reaches the network again.
#[test]
fn a_deleted_account_is_terminal_for_that_profile() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("Keep me");
    mac.sync().unwrap();
    let http = HttpTransport::new(&mac.sync);
    assert_eq!(
        http.delete_account(&mac.token(), Some(0), "rq-1").unwrap(),
        1
    );
    assert_eq!(mac.sync(), Err(CycleError::AccountDeleted));

    let dead = "http://127.0.0.1:9/";
    assert_eq!(
        mac.sync_via(dead),
        Err(CycleError::AccountDeleted),
        "a forced cycle still makes no request"
    );
    assert_eq!(mac.delete_via(dead), Err(CycleError::AccountDeleted));
    assert_eq!(mac.titles(), vec!["Keep me"]);
}

/// NAU-154 round 1 (H2): the desktop binds the epoch before it deletes, so a computer that
/// never synced can still delete its account.
#[test]
fn a_computer_that_never_synced_can_still_delete_its_account() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("Unsynced work");
    assert_eq!(mac.delete(), Ok(1));

    let fresh = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    fresh.sync().unwrap();
    assert!(
        fresh.titles().is_empty(),
        "the service holds nothing for the account: {:?}",
        fresh.titles()
    );
}

/// NAU-154 round 1 (H2): a delayed delete retry from an older generation can't erase work
/// uploaded after a later deletion.
#[test]
fn a_delayed_delete_retry_cannot_erase_work_uploaded_after_a_later_deletion() {
    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    mac.add("First");
    mac.sync().unwrap();
    assert_eq!(mac.delete(), Ok(1));

    let http = HttpTransport::new(&mac.sync);
    let win = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    assert_eq!(
        http.delete_account(&win.token(), Some(1), "rq-later")
            .unwrap(),
        2
    );
    let mut newer = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    newer.add("Work after both deletes");
    let ops = newer.queued();
    http.push_at(&newer.token(), &newer.device_id(), Some(2), &ops)
        .unwrap();

    assert!(
        mac.delete().is_err(),
        "the delayed retry is refused instead of deleting again"
    );
    let reader = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    reader.sync().unwrap();
    assert_eq!(reader.titles(), vec!["Work after both deletes"]);
}

/// SESS-18 final, AC4: History edits sync as fields of their own, so deleting the account has
/// to take them with it. A stale computer's queued link and category never reach the service
/// again, and a new computer starts without them.
#[test]
fn a_deleted_accounts_links_and_categories_never_come_back() {
    const MIN: i64 = 60_000;
    fn run(e: &mut Engine, from: i64, to: i64) {
        let mut t = from + 15_000;
        while t < to {
            e.tick(t).unwrap();
            t += 15_000;
        }
        e.tick(to).unwrap();
    }
    fn text(db: &std::path::Path, q: &str) -> String {
        store::open(db)
            .unwrap()
            .query_row(q, [], |r| r.get(0))
            .unwrap()
    }

    let f = fixture();
    let mut mac = device(&f, "user_ana", f.sign_in("user_ana"));
    let mut win = device(&f, "user_ana", f.sign_in("user_ana"));
    let spec = mac.engine.task_create(T0, "Write spec", None).unwrap();
    mac.engine.start_focus(T0 + MIN, None).unwrap();
    run(&mut mac.engine, T0 + MIN, T0 + 27 * MIN);
    let session = text(
        &mac.db,
        "SELECT id FROM sessions WHERE outcome = 'completed'",
    );
    mac.engine.link_session(&session, Some(&spec)).unwrap();
    mac.engine.set_session_category(&session, "Study").unwrap();
    mac.sync().unwrap();
    win.sync().unwrap();
    for d in [&mac, &win] {
        assert_eq!(
            text(
                &d.db,
                &format!("SELECT category FROM sessions WHERE id = '{session}'")
            ),
            "Study"
        );
        assert_eq!(
            text(
                &d.db,
                &format!(
                    "SELECT COALESCE(task_id, 'none') FROM segments WHERE session_id = '{session}'"
                )
            ),
            spec
        );
    }

    // Windows edits the link and the category while the Mac deletes the account.
    win.engine.link_session(&session, None).unwrap();
    win.engine.set_session_category(&session, "Play").unwrap();
    let queued = win.queued();
    assert_eq!(queued.len(), 1, "one record changed: {queued:?}");
    let fields: Vec<&str> = queued[0].fields.keys().map(String::as_str).collect();
    assert_eq!(fields, vec!["category", "link"], "both edits are queued");
    assert_eq!(mac.delete(), Ok(1));
    assert_eq!(win.sync(), Err(CycleError::AccountDeleted));
    assert_eq!(
        win.sync(),
        Err(CycleError::AccountDeleted),
        "a retry is refused too"
    );

    let fresh = device_at(&f, "user_ana", f.sign_in("user_ana"), after_now());
    fresh.sync().unwrap();
    let now = T0 + 27 * MIN;
    let day = work_time_core::engine::local_day(now);
    let h = fresh.engine.history(&day, now).unwrap();
    assert!(
        h.selected.entries.is_empty(),
        "no session came back: {:?}",
        h.selected.entries
    );
    assert!(fresh.titles().is_empty());
    assert_eq!(
        fresh.engine.categories().unwrap(),
        vec!["General".to_string()],
        "the category came back with nothing"
    );
}
