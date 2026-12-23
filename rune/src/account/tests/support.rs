//! One isolated computer running the real accounts service: a temp data folder, an in-memory
//! keychain, a real engine behind a test engine owner, a scripted browser, and the real sync
//! service plus fake Clerk from `e2e/sync-fixture.ts`. Synthetic accounts only.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use work_time_core::engine::Engine;
use work_time_core::export::{Export, ExportFormat};
use work_time_core::model::{CmdResult, CommandError};
use work_time_core::profile;

use crate::account::auth::{AuthConfig, AuthError, MemoryStore, TokenStore, Tokens};
use crate::account::service::{
    AccountUpdate, Accounts, Browser, Calendar, EngineGate, Parts, Revoke,
};
use crate::account::session::Session;
use crate::account::sync::SyncConfig;

pub struct Fixture {
    child: Child,
    pub issuer: String,
    pub sync: String,
    control: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn fixture() -> Fixture {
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
    /// Who the hosted sign-in page signs in next.
    pub fn next_person(&self, sub: &str, email: &str) {
        ureq::post(&format!("{}/person", self.control))
            .send_json(serde_json::json!({ "sub": sub, "email": email }))
            .unwrap();
    }
}

pub fn wall() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// The engine's single owner, as the shell's timer service would be.
pub struct Gate {
    pub engine: Mutex<Engine>,
    pub switches: Mutex<Vec<PathBuf>>,
    /// Runs once at the next blocker check: something else the person does at that moment.
    pub meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// A stopped clock at this time; 0 follows the wall clock.
    pub clock: AtomicI64,
}

impl EngineGate for Gate {
    fn now(&self) -> i64 {
        match self.clock.load(Ordering::SeqCst) {
            0 => wall(),
            at => at,
        }
    }
    fn blocker(&self) -> Option<&'static str> {
        let meanwhile = self.meanwhile.lock().unwrap().take();
        if let Some(f) = meanwhile {
            f();
        }
        let e = self.engine.lock().unwrap();
        e.phase().ok().and_then(|p| profile::switch_blocker(&p))
    }
    fn switch_profile(&self, dir: &Path) -> Result<(), CommandError> {
        let mut e = self.engine.lock().unwrap();
        profile::switch_profile(&mut e, dir, wall())?;
        self.switches.lock().unwrap().push(dir.to_path_buf());
        Ok(())
    }
    fn refresh(&self) {}
    fn export(&self, format: ExportFormat) -> CmdResult<Export> {
        self.engine.lock().unwrap().export(format, wall())
    }
}

/// A person who approves in the browser: follows Clerk's redirect back to the loopback callback.
pub struct Approves(pub Mutex<Vec<String>>, pub std::sync::atomic::AtomicBool);

impl Browser for Approves {
    fn open(&self, url: &str, _flow: u64) -> Result<(), AuthError> {
        self.0.lock().unwrap().push(url.to_string());
        if self.1.load(Ordering::SeqCst) {
            return Ok(());
        }
        let url = url.to_string();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            let _ = ureq::get(&url).call();
        });
        Ok(())
    }
}

/// Calendar with no grant on this computer; records what sign-out asked of it.
#[derive(Default)]
pub struct NoGrant(pub Mutex<Vec<PathBuf>>);

impl Calendar for NoGrant {
    fn forget_for_sign_out(&self, profile: &Path) -> Result<Option<Revoke>, String> {
        self.0.lock().unwrap().push(profile.to_path_buf());
        Ok(None)
    }
    fn account_changed(&self) {}
}

/// A keychain the test can read, shared with the session.
pub struct Keychain(pub Arc<MemoryStore>);

impl TokenStore for Keychain {
    fn save(&self, id: &str, t: &Tokens) -> Result<(), AuthError> {
        self.0.save(id, t)
    }
    fn load(&self, id: &str) -> Result<Option<Tokens>, AuthError> {
        self.0.load(id)
    }
    fn delete(&self, id: &str) -> Result<(), AuthError> {
        self.0.delete(id)
    }
}

pub struct Computer {
    pub base: PathBuf,
    pub accounts: Accounts,
    pub gate: Arc<Gate>,
    pub keychain: Arc<MemoryStore>,
    pub browser: Arc<Approves>,
    pub calendar: Arc<NoGrant>,
    pub updates: Arc<Mutex<Vec<AccountUpdate>>>,
}

static N: AtomicU32 = AtomicU32::new(0);

pub fn temp_base(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "wt-account-{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

/// A computer with this data folder. `issuer`/`sync` unset means that piece isn't set up in
/// this build.
pub fn computer(base: PathBuf, issuer: Option<&str>, sync: Option<&str>) -> Computer {
    computer_with(base, issuer, sync, Arc::new(MemoryStore::default()))
}

/// The same computer after Work Time was closed and opened again.
pub fn reopened(c: Computer, issuer: &str, sync: &str) -> Computer {
    let (base, keychain) = (c.base.clone(), c.keychain.clone());
    drop(c);
    computer_with(base, Some(issuer), Some(sync), keychain)
}

fn computer_with(
    base: PathBuf,
    issuer: Option<&str>,
    sync: Option<&str>,
    keychain: Arc<MemoryStore>,
) -> Computer {
    let config = AuthConfig::parse(issuer.map(Into::into), Some("client_test".into()), None);
    let (session, dir) = Session::load(
        base.clone(),
        config,
        Box::new(Keychain(keychain.clone())),
        Box::new(|_| Ok(())),
    );
    let (engine, _) = profile::open_profile(&dir, wall()).unwrap();
    let gate = Arc::new(Gate {
        engine: Mutex::new(engine),
        switches: Mutex::default(),
        meanwhile: Mutex::default(),
        clock: AtomicI64::new(0),
    });
    let browser = Arc::new(Approves(Mutex::default(), Default::default()));
    let calendar = Arc::new(NoGrant::default());
    let updates: Arc<Mutex<Vec<AccountUpdate>>> = Arc::default();
    let sink = updates.clone();
    let downloads = base.join("Downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let accounts = Accounts::new(Parts {
        session,
        sync: SyncConfig::parse(sync.map(Into::into)),
        engine: gate.clone(),
        browser: browser.clone(),
        calendar: calendar.clone(),
        downloads: Box::new(move || Some(downloads.clone())),
        publish: Box::new(move |u| sink.lock().unwrap().push(u)),
    });
    Computer {
        base,
        accounts,
        gate,
        keychain,
        browser,
        calendar,
        updates,
    }
}

pub fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Computer {
    pub fn titles(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .gate
            .engine
            .lock()
            .unwrap()
            .tasks()
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        v.sort();
        v
    }

    pub fn add(&self, title: &str) {
        self.gate
            .engine
            .lock()
            .unwrap()
            .task_create(wall(), title, None)
            .unwrap();
    }
}
