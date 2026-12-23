//! The swap. Windows won't replace a running program, so a copy of the installed one does it
//! from the updates folder: it waits for the app to close, checks the setup again, runs it, puts
//! the old program back if that failed, and opens the app either way.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::trust::Trust;
use crate::{Problem, Version, installed};

pub const FLAG: &str = "--apply-update";
const HELPER: &str = "work-time-update.exe";
const OUTCOME: &str = "outcome.json";
const CLOSING: Duration = Duration::from_secs(60);

/// One update, ready to go once the app has closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub setup: PathBuf,
    pub version: Version,
    /// The installed program.
    pub app: PathBuf,
}

/// How the last update ended, for the app to say when it opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub version: String,
    pub problem: Option<Problem>,
}

/// What the swap does to the computer, apart from checking the setup.
pub trait System {
    /// Runs the setup over `folder` and says whether it finished.
    fn run(&self, setup: &Path, folder: &Path) -> bool;
    /// The version the setup's uninstall entry names now.
    fn version(&self) -> Option<String>;
    fn open(&self, app: &Path);
}

impl Job {
    /// Puts the helper beside the setup, so a full disk shows before the app closes.
    pub fn prepare(&self) -> Result<(), Problem> {
        fs::copy(&self.app, self.helper())
            .map(|_| ())
            .map_err(|_| Problem::Storage)
    }

    fn folder(&self) -> &Path {
        self.setup.parent().unwrap_or(Path::new("."))
    }

    fn helper(&self) -> PathBuf {
        self.folder().join(HELPER)
    }

    fn args(&self) -> [OsString; 4] {
        [
            FLAG.into(),
            self.setup.clone().into(),
            self.version.to_string().into(),
            self.app.clone().into(),
        ]
    }

    pub fn from_args(mut args: impl Iterator<Item = OsString>) -> Option<Self> {
        Some(Job {
            setup: args.next()?.into(),
            version: args.next()?.to_str()?.parse().ok()?,
            app: args.next()?.into(),
        })
    }

    /// Starts the helper. The app calls it as the last thing before its process ends.
    pub fn hand_over(&self) -> Result<(), Problem> {
        Command::new(self.helper())
            .args(self.args())
            .current_dir(self.folder())
            .spawn()
            .map(|_| ())
            .map_err(|_| {
                self.record(Some(Problem::Storage));
                Problem::Storage
            })
    }

    fn record(&self, problem: Option<Problem>) {
        let outcome = Outcome {
            version: self.version.to_string(),
            problem,
        };
        if let Ok(json) = serde_json::to_vec(&outcome) {
            let _ = fs::write(self.folder().join(OUTCOME), json);
        }
    }

    /// The helper's whole life.
    pub fn apply(&self, trust: &dyn Trust, system: &dyn System) -> Result<(), Problem> {
        let done = self.swap(trust, system);
        self.record(done.err());
        system.open(&self.app);
        done
    }

    fn swap(&self, trust: &dyn Trust, system: &dyn System) -> Result<(), Problem> {
        closed(&self.app, CLOSING)?;
        let held = trust.check(&self.setup, &self.version)?;
        let folder = self.app.parent().ok_or(Problem::Storage)?;
        let finished = system.run(&self.setup, folder);
        drop(held);
        if finished && self.app.is_file() && system.version() == Some(self.version.to_string()) {
            return Ok(());
        }
        // The helper is a copy of the program that was working before.
        let _ = fs::copy(self.helper(), &self.app);
        Err(Problem::Setup)
    }
}

/// Waits until no process runs `app`: Windows refuses to open a running program for writing.
fn closed(app: &Path, limit: Duration) -> Result<(), Problem> {
    let by = Instant::now() + limit;
    while OpenOptions::new().append(true).open(app).is_err() {
        if Instant::now() >= by {
            return Err(Problem::StillOpen);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// How the last update ended, once, then clears the updates folder. The helper may still be
/// closing; what can't be removed now goes at the next launch.
pub fn finish(dir: &Path) -> Option<Outcome> {
    let outcome = fs::read(dir.join(OUTCOME))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    clear(dir);
    outcome
}

pub fn clear(dir: &Path) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        let _ = fs::remove_file(file.path());
    }
}

/// The real setup, registry and app.
pub struct Windows;

impl System for Windows {
    fn run(&self, setup: &Path, folder: &Path) -> bool {
        let mut to = OsString::from("/DIR=");
        to.push(folder);
        let mut log = OsString::from("/LOG=");
        log.push(setup.with_file_name("setup.log"));
        Command::new(setup)
            .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
            .arg(to)
            .arg(log)
            .status()
            .is_ok_and(|s| s.success())
    }

    fn version(&self) -> Option<String> {
        installed::entry().map(|(_, version)| version)
    }

    fn open(&self, app: &Path) {
        let _ = Command::new(app)
            .current_dir(app.parent().unwrap_or(Path::new(".")))
            .spawn();
    }
}
