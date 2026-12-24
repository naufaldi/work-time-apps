//! The swap. Windows won't replace a running program, so a copy of the installed one does it
//! from the updates folder: it waits for the app to close, checks the setup again, runs it, puts
//! the old program back if that broke it, and opens the app.
//!
//! The copy is made when the person asks to restart and is held against changes until it runs.
//! It is told only which version to install; it finds the setup and the app by itself.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::owner::signature_of;
use crate::trust::Trust;
use crate::{Problem, Version, installed, release};

pub const FLAG: &str = "--apply-update";
const HELPER: &str = "work-time-update.exe";
const OUTCOME: &str = "outcome.json";
const CLOSING: Duration = Duration::from_secs(60);
const RESTORES: u32 = 50;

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

/// An update whose helper is in place. While this lives nothing can change, replace or move the
/// helper, so what starts is what was checked.
#[derive(Debug)]
pub struct Staged {
    job: Job,
    _helper: File,
}

impl Staged {
    pub fn job(&self) -> &Job {
        &self.job
    }

    /// Starts the helper. The app calls it as the last thing before its process ends.
    pub fn hand_over(&self) -> Result<(), Problem> {
        Command::new(self.job.helper())
            .arg(FLAG)
            .arg(self.job.version.to_string())
            .current_dir(self.job.folder())
            .spawn()
            .map(|_| ())
            .map_err(|_| {
                self.job.record(Some(Problem::Storage));
                Problem::Storage
            })
    }
}

impl Job {
    /// Leaves only the setup, its signature and a fresh copy of the installed program in the
    /// updates folder.
    pub fn stage(&self) -> Result<Staged, Problem> {
        let failed = |_: io::Error| Problem::Storage;
        let helper = self.helper();
        if !real(self.folder()) {
            return Err(Problem::Storage);
        }
        for file in fs::read_dir(self.folder()).map_err(failed)? {
            let file = file.map_err(failed)?.path();
            if file != self.setup && file != signature_of(&self.setup) {
                remove(&file).map_err(failed)?;
            }
        }
        fs::copy(&self.app, &helper).map_err(failed)?;
        let held = hold(&helper).map_err(failed)?;
        if !real(self.folder()) || !same(&self.app, &helper) {
            return Err(Problem::Storage);
        }
        Ok(Staged {
            job: self.clone(),
            _helper: held,
        })
    }

    /// The update the helper was started for: `args` after [`FLAG`], the running `program`, the
    /// updates folder `dir` and the setup's uninstall entry. `None` for any other program, for
    /// a version the installed copy wouldn't be offered, and when nothing is installed.
    pub fn asked(
        mut args: impl Iterator<Item = OsString>,
        program: &Path,
        dir: &Path,
        entry: Option<(PathBuf, String)>,
    ) -> Option<Self> {
        let version: Version = args.next()?.to_str()?.parse().ok()?;
        let (home, have) = entry?;
        let job = Job {
            setup: dir.join(release::setup_name(&version)),
            app: home.join("work-time.exe"),
            version,
        };
        (args.next().is_none()
            && is_helper(program, dir)
            && job.version.follows(&have.parse().ok()?))
        .then_some(job)
    }

    fn folder(&self) -> &Path {
        self.setup.parent().unwrap_or(Path::new("."))
    }

    fn helper(&self) -> PathBuf {
        self.folder().join(HELPER)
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
        let closed = closed(&self.app, CLOSING);
        // Another program is there now, such as one from a setup run by hand: leave it alone.
        if !same(&self.app, &self.helper()) {
            return Err(Problem::Setup);
        }
        let done = closed.and_then(|()| self.swap(trust, system));
        self.record(done.err());
        if done.is_ok() || same(&self.app, &self.helper()) {
            system.open(&self.app);
        } else {
            // The old program couldn't be put back, and this copy of it still works.
            system.open(&self.helper());
        }
        done
    }

    fn swap(&self, trust: &dyn Trust, system: &dyn System) -> Result<(), Problem> {
        let held = trust.check(&self.setup, &self.version)?;
        let folder = self.app.parent().ok_or(Problem::Storage)?;
        let have = system.version().and_then(|v| v.parse().ok());
        if !have.is_some_and(|have| self.version.follows(&have)) {
            return Err(Problem::Setup);
        }
        let finished = system.run(&self.setup, folder);
        drop(held);
        if finished && self.app.is_file() && system.version() == Some(self.version.to_string()) {
            return Ok(());
        }
        self.restore();
        Err(Problem::Setup)
    }

    /// Puts the old program back if the setup changed it, in one step, so a full disk or a crash
    /// never leaves half a program.
    fn restore(&self) {
        for _ in 0..RESTORES {
            if same(&self.app, &self.helper()) || self.put_back().is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn put_back(&self) -> io::Result<()> {
        let name = format!("work-time.restore-{}", std::process::id());
        let beside = self.app.with_file_name(name);
        // Only ever a new file: one that is already there belongs to someone else.
        let mut file = File::create_new(&beside)?;
        let copied = io::copy(&mut File::open(self.helper())?, &mut file)
            .and_then(|_| file.sync_all())
            .and_then(|()| {
                drop(file);
                if same(&beside, &self.helper()) {
                    fs::rename(&beside, &self.app)
                } else {
                    Err(io::ErrorKind::InvalidData.into())
                }
            });
        if copied.is_err() {
            let _ = fs::remove_file(&beside);
        }
        copied
    }
}

/// Opens a file so that others may read and run it but not write, rename or delete it (Windows
/// only; elsewhere it is just opened).
pub(crate) fn hold(file: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    }
    options.read(true).open(file)
}

/// A folder itself, not a link to one somewhere else.
fn real(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
}

/// Whether both files can be read and hold the same bytes.
fn same(a: &Path, b: &Path) -> bool {
    let read = |file: &Path| {
        let mut bytes = Vec::new();
        File::open(file)?.read_to_end(&mut bytes)?;
        io::Result::Ok(bytes)
    };
    matches!((read(a), read(b)), (Ok(a), Ok(b)) if a == b)
}

fn remove(path: &Path) -> io::Result<()> {
    if real(path) {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path).or_else(|_| fs::remove_dir(path))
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

/// Whether `program` is the copy in the updates folder `dir`. Opened as the app, it stands in for
/// an installed program that couldn't be put back.
pub fn is_helper(program: &Path, dir: &Path) -> bool {
    let helper = dir.join(HELPER).canonicalize();
    real(dir) && matches!((program.canonicalize(), helper), (Ok(a), Ok(b)) if a == b)
}

/// How the last update ended, left in place.
pub fn outcome(dir: &Path) -> Option<Outcome> {
    serde_json::from_slice(&fs::read(dir.join(OUTCOME)).ok()?).ok()
}

/// How the last update ended, once, then clears the updates folder. The helper may still be
/// closing; what can't be removed now goes at the next launch.
pub fn finish(dir: &Path) -> Option<Outcome> {
    let outcome = outcome(dir);
    clear(dir);
    outcome
}

pub fn clear(dir: &Path) {
    if !real(dir) {
        return;
    }
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        let _ = remove(&file.path());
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
