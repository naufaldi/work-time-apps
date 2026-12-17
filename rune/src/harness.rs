//! A test-only engine owner: the stand-in for the shell's timer service (NAU-423) until it is
//! wired in. It owns a real `work_time_core` engine on a real profile folder, on its own thread,
//! and keeps the alerts it claims in its own sink. The test drives its clock and its ticks.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use work_time_core::model::Alert;
use work_time_core::{commands, profile};

use crate::engine::{Command, EngineLink, Inbox, Update};

pub const T0: i64 = 1_797_238_800_000;
pub const MIN: i64 = 60_000;

enum Msg {
    Command(Command),
    Tick,
    Flush(Sender<()>),
}

/// Handle a test keeps to drive the fixture after attaching it.
#[derive(Clone)]
pub struct Fixture {
    tx: Arc<Mutex<Option<Sender<Msg>>>>,
    pub clock: Arc<AtomicI64>,
    pub alerts: Arc<Mutex<Vec<Alert>>>,
}

struct Link(Sender<Msg>);

impl EngineLink for Link {
    fn send(&self, command: Command) {
        let _ = self.0.send(Msg::Command(command));
    }
}

impl Fixture {
    pub fn new(now: i64) -> Self {
        Fixture {
            tx: Arc::default(),
            clock: Arc::new(AtomicI64::new(now)),
            alerts: Arc::default(),
        }
    }

    /// The `connect` for `AppState::attach`: opens the profile in `dir` on the owner thread.
    pub fn connect(&self, dir: PathBuf) -> impl FnOnce(Inbox) -> Box<dyn EngineLink> + use<> {
        let me = self.clone();
        move |inbox| {
            let (tx, rx) = channel::<Msg>();
            *me.tx.lock().unwrap() = Some(tx.clone());
            std::thread::spawn(move || {
                let now = me.clock.load(Ordering::SeqCst);
                let mut engine = match profile::open_profile(&dir, now) {
                    Ok((engine, launch)) => {
                        me.alerts.lock().unwrap().extend(launch);
                        engine
                    }
                    Err(e) => {
                        inbox.push(Update::OpenFailed(e.to_string()));
                        return;
                    }
                };
                match commands::get_snapshot(&mut engine, now) {
                    Ok(o) => inbox.push(Update::Snapshot(Box::new(o.snapshot))),
                    Err(e) => inbox.push(Update::OpenFailed(e.to_string())),
                }
                for msg in rx {
                    let now = me.clock.load(Ordering::SeqCst);
                    let outcome = match msg {
                        Msg::Command(c) => c.run(&mut engine, now),
                        Msg::Tick => commands::tick(&mut engine, now),
                        Msg::Flush(done) => {
                            let _ = done.send(());
                            continue;
                        }
                    };
                    match outcome {
                        Ok(o) => {
                            me.alerts.lock().unwrap().extend(o.alerts);
                            inbox.push(Update::Snapshot(Box::new(o.snapshot)));
                        }
                        Err(e) => inbox.push(Update::Rejected(e.to_string())),
                    }
                }
            });
            Box::new(Link(tx))
        }
    }

    pub fn tick(&self) {
        self.send(Msg::Tick);
    }

    /// Waits until the owner thread has handled everything sent before this call.
    pub fn flush(&self) {
        let (done, wait) = channel();
        self.send(Msg::Flush(done));
        let _ = wait.recv();
    }

    fn send(&self, msg: Msg) {
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(msg);
        }
    }

    pub fn alerts(&self) -> Vec<Alert> {
        self.alerts.lock().unwrap().clone()
    }
}

/// A fresh, empty folder for one test's profile data.
pub fn temp_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "work-time-root-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn local(base: &Path) -> PathBuf {
    profile::local_profile(base)
}
