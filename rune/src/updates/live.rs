//! The one running update service. Requests and the download run on worker threads; every change
//! wakes the window.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rune::Waker;
use serde::{Deserialize, Serialize};
use work_time_update::apply::{self, Job, Staged};
use work_time_update::download::Source;
use work_time_update::installed::{self, Edition};
use work_time_update::trust::{Authenticode, Trust};
use work_time_update::{Problem, Release, Version};

const HOUR_MS: i64 = 60 * 60_000;
/// How often a running app looks for a newer version by itself.
const AGAIN_MS: i64 = 12 * HOUR_MS;
/// How soon it looks again when it couldn't reach the list.
const RETRY_MS: i64 = HOUR_MS;
/// How long "Later" keeps one version out of the bar.
const LATER_MS: i64 = 7 * 24 * HOUR_MS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Nothing newer is known.
    Quiet,
    Checking,
    /// The person asked and this is the newest version.
    Newest,
    /// The person asked and the list couldn't be read.
    Unchecked,
    Offered(Release),
    Downloading {
        release: Release,
        done: u64,
    },
    Ready(Job),
    Failed {
        version: Version,
        /// `None` after a restart, when only the outcome is known.
        release: Option<Release>,
        problem: Problem,
    },
}

impl Stage {
    pub fn version(&self) -> Option<&Version> {
        match self {
            Stage::Offered(release) | Stage::Downloading { release, .. } => Some(&release.version),
            Stage::Ready(job) => Some(&job.version),
            Stage::Failed { version, .. } => Some(version),
            Stage::Quiet | Stage::Checking | Stage::Newest | Stage::Unchecked => None,
        }
    }
}

/// What the window draws.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub edition: Edition,
    pub stage: Stage,
    /// This build names a publisher and an owner key, so it can check and install a setup.
    pub installs: bool,
    /// The person said "Later" to this version.
    pub later: bool,
}

impl View {
    pub fn can_install(&self, release: &Release) -> bool {
        self.installs && release.signed
    }
}

/// "Later", kept in `<data dir>/updates.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Later {
    version: String,
    until: i64,
}

struct Shared {
    stage: Stage,
    next_check: i64,
    later: Option<Later>,
    /// Moves when a download starts or is cancelled, so an old one can't report into a new one.
    turn: u64,
    /// The update to run once the app has closed.
    leaving_for: Option<Arc<Staged>>,
}

struct Inner {
    edition: Edition,
    source: Source,
    trust: Box<dyn Trust>,
    dir: PathBuf,
    shared: Mutex<Shared>,
    /// One download at a time in the updates folder: a new one waits for a cancelled one to end.
    folder: Mutex<()>,
    waker: Mutex<Option<Waker>>,
}

/// Cheap to clone; every clone is the same service.
#[derive(Clone)]
pub struct Updates(Arc<Inner>);

impl std::fmt::Debug for Updates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Updates").finish_non_exhaustive()
    }
}

impl Updates {
    /// This copy of Work Time, GitHub's releases and the publishers this build accepts.
    pub fn local(data_dir: &Path) -> Self {
        let edition = if rune::is_headless() {
            Edition::Elsewhere
        } else {
            let copy = std::env::current_exe()
                .is_ok_and(|me| apply::is_helper(&me, &data_dir.join("updates")));
            if copy {
                Edition::StandIn
            } else {
                installed::running()
            }
        };
        Self::new(data_dir, edition, source(data_dir), trust(data_dir))
    }

    pub fn new(data_dir: &Path, edition: Edition, source: Source, trust: Box<dyn Trust>) -> Self {
        // Only the installed copy: the folder isn't another copy's to clear.
        let stage = match &edition {
            Edition::Installed { version: have, .. } => apply::finish(&data_dir.join("updates"))
                .and_then(|last| {
                    let version: Version = last.version.parse().ok()?;
                    let problem = last.problem?;
                    version.follows(have).then_some(Stage::Failed {
                        version,
                        release: None,
                        problem,
                    })
                }),
            // It is the last good copy, so it clears nothing. The outcome only tells which version
            // it was; a full disk may have kept it from being saved.
            Edition::StandIn => apply::outcome(&data_dir.join("updates")).and_then(|last| {
                Some(Stage::Failed {
                    version: last.version.parse().ok()?,
                    release: None,
                    problem: last.problem?,
                })
            }),
            Edition::Portable | Edition::Elsewhere => None,
        }
        .unwrap_or(Stage::Quiet);
        let later = std::fs::read(data_dir.join("updates.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        Updates(Arc::new(Inner {
            edition,
            source,
            trust,
            dir: data_dir.to_path_buf(),
            shared: Mutex::new(Shared {
                stage,
                next_check: i64::MIN,
                later,
                turn: 0,
                leaving_for: None,
            }),
            folder: Mutex::new(()),
            waker: Mutex::new(None),
        }))
    }

    pub fn set_waker(&self, waker: Waker) {
        *self.0.waker.lock().unwrap_or_else(PoisonError::into_inner) = Some(waker);
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.0.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        let waker = self
            .0
            .waker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = waker {
            wake();
        }
    }

    pub fn view(&self, now: i64) -> View {
        let s = self.shared();
        View {
            edition: self.0.edition.clone(),
            stage: s.stage.clone(),
            installs: self.0.trust.ready(),
            later: s.stage.version().is_some_and(|v| {
                s.later
                    .as_ref()
                    .is_some_and(|l| l.version == v.to_string() && now < l.until)
            }),
        }
    }

    /// Looks for a newer version when it is time, without a word if that fails.
    pub fn tick(&self, now: i64) {
        let due = {
            let s = self.shared();
            now >= s.next_check
                && matches!(
                    s.stage,
                    Stage::Quiet | Stage::Newest | Stage::Unchecked | Stage::Offered(_)
                )
        };
        if due {
            self.look(now, false);
        }
    }

    /// "Check for updates".
    pub fn check(&self, now: i64) {
        self.look(now, true);
    }

    fn look(&self, now: i64, asked: bool) {
        let Edition::Installed { version, .. } = &self.0.edition else {
            return;
        };
        let before = {
            let mut s = self.shared();
            if matches!(
                s.stage,
                Stage::Checking | Stage::Downloading { .. } | Stage::Ready(_)
            ) {
                return;
            }
            s.next_check = now.saturating_add(AGAIN_MS);
            let before = s.stage.clone();
            if asked {
                s.stage = Stage::Checking;
            }
            before
        };
        let (me, version) = (self.clone(), version.clone());
        let looked = {
            let before = before.clone();
            move || {
                let found = me.0.source.check(&version);
                me.looked(now, asked, before, found);
            }
        };
        if !worker(looked) {
            self.looked(now, asked, before, Err(Problem::Offline));
        }
    }

    fn looked(
        &self,
        now: i64,
        asked: bool,
        before: Stage,
        found: Result<Option<Release>, Problem>,
    ) {
        {
            let mut s = self.shared();
            let waiting = if asked { &Stage::Checking } else { &before };
            if s.stage != *waiting {
                return;
            }
            s.stage = match found {
                Ok(Some(release)) => Stage::Offered(release),
                Ok(None) if asked => Stage::Newest,
                Ok(None) => Stage::Quiet,
                Err(_) => {
                    s.next_check = now.saturating_add(RETRY_MS);
                    if asked { Stage::Unchecked } else { before }
                }
            };
        }
        self.wake();
    }

    /// Keeps this version out of the bar for a week. A newer one shows at once.
    pub fn later(&self, now: i64) {
        let mut s = self.shared();
        let Some(version) = s.stage.version() else {
            return;
        };
        let later = Later {
            version: version.to_string(),
            until: now.saturating_add(LATER_MS),
        };
        if let Ok(json) = serde_json::to_vec(&later) {
            // Not saved only means it is offered again at the next launch.
            let _ = std::fs::write(self.0.dir.join("updates.json"), json);
        }
        s.later = Some(later);
    }

    /// Downloads the offered version, or tries a failed one again.
    pub fn download(&self, now: i64) {
        let Edition::Installed { app, .. } = &self.0.edition else {
            return;
        };
        let (release, turn) = {
            let mut s = self.shared();
            let release = match &s.stage {
                _ if !self.0.trust.ready() => return,
                Stage::Offered(release)
                | Stage::Failed {
                    release: Some(release),
                    ..
                } if release.signed => release.clone(),
                Stage::Failed { release: None, .. } => {
                    drop(s);
                    return self.check(now);
                }
                _ => return,
            };
            s.turn += 1;
            s.stage = Stage::Downloading {
                release: release.clone(),
                done: 0,
            };
            (release, s.turn)
        };
        let me = self.clone();
        let (fetching, app) = (release.clone(), app.clone());
        if !worker(move || {
            let got = me.fetch(&fetching, app, turn);
            me.fetched(fetching, turn, got);
        }) {
            self.fetched(release, turn, Err(Problem::Storage));
        }
    }

    /// The setup, downloaded and checked.
    fn fetch(&self, release: &Release, app: PathBuf, turn: u64) -> Result<Job, Problem> {
        let _alone = self.0.folder.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = || self.shared().turn == turn;
        if !wanted() {
            return Err(Problem::Cancelled);
        }
        let dir = self.0.dir.join("updates");
        apply::clear(&dir);
        let progress = |bytes| {
            let mut s = self.shared();
            if s.turn != turn {
                return;
            }
            if let Stage::Downloading { release, done } = &mut s.stage {
                let step = |n: u64| n * 100 / release.size.max(1);
                let moved = step(bytes) != step(*done);
                *done = bytes;
                drop(s);
                if moved {
                    self.wake();
                }
            }
        };
        let job = Job {
            setup: self.0.source.fetch(release, &dir, &progress, &wanted)?,
            version: release.version.clone(),
            app,
        };
        let checked = self.0.trust.check(&job.setup, &job.version);
        if checked.is_err() {
            apply::clear(&dir);
        }
        checked.map(|_| job)
    }

    fn fetched(&self, release: Release, turn: u64, got: Result<Job, Problem>) {
        {
            let mut s = self.shared();
            if s.turn != turn {
                return;
            }
            s.stage = match got {
                Ok(job) => Stage::Ready(job),
                Err(problem) => Stage::Failed {
                    version: release.version.clone(),
                    release: Some(release),
                    problem,
                },
            };
        }
        self.wake();
    }

    /// Stops the download and offers the version again.
    pub fn cancel(&self) {
        let mut s = self.shared();
        if let Stage::Downloading { release, .. } = &s.stage {
            s.stage = Stage::Offered(release.clone());
            s.turn += 1;
        }
    }

    pub fn ready(&self) -> Option<Job> {
        match &self.shared().stage {
            Stage::Ready(job) => Some(job.clone()),
            _ => None,
        }
    }

    /// Gets this update ready to start once the app has closed. False, with the reason shown,
    /// when it can't be.
    pub fn leave_for(&self, job: &Job) -> bool {
        let mut s = self.shared();
        if s.leaving_for.is_some() {
            return true;
        }
        match job.stage() {
            Ok(staged) => s.leaving_for = Some(Arc::new(staged)),
            Err(problem) => {
                s.stage = Stage::Failed {
                    version: job.version.clone(),
                    release: None,
                    problem,
                }
            }
        }
        s.leaving_for.is_some()
    }

    /// The timer kept the app open: the update waits to be asked for again.
    pub fn call_off(&self) {
        self.shared().leaving_for = None;
    }

    pub fn leaving_for(&self) -> Option<Arc<Staged>> {
        self.shared().leaving_for.clone()
    }
}

fn worker(run: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new()
        .name("updates".into())
        .spawn(run)
        .is_ok()
}

#[cfg(not(feature = "e2e-update"))]
fn source(_: &Path) -> Source {
    Source::github()
}

#[cfg(not(feature = "e2e-update"))]
pub fn trust(_: &Path) -> Box<dyn Trust> {
    Box::new(Authenticode::pinned())
}

/// Test only (the `e2e-update` feature, never in a release): `<data dir>/update-test.json`
/// names the loopback release server, throwaway publisher and owner key of the Windows update
/// flow.
#[cfg(feature = "e2e-update")]
#[derive(Deserialize)]
struct TestSetup {
    list: String,
    files: String,
    subject: String,
    owner: String,
}

#[cfg(feature = "e2e-update")]
fn test_setup(dir: &Path) -> TestSetup {
    let json = std::fs::read(dir.join("update-test.json")).expect("update-test.json");
    serde_json::from_slice(&json).expect("update-test.json")
}

#[cfg(feature = "e2e-update")]
fn source(dir: &Path) -> Source {
    let test = test_setup(dir);
    Source {
        list: test.list,
        files: test.files,
        plain: true,
    }
}

#[cfg(feature = "e2e-update")]
pub fn trust(dir: &Path) -> Box<dyn Trust> {
    let test = test_setup(dir);
    Box::new(Authenticode {
        publishers: vec![work_time_update::trust::Publisher {
            subject: test.subject,
            identity: None,
        }],
        owner: vec![work_time_update::owner::key(&test.owner).expect("the test owner's key")],
    })
}
