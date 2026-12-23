//! The one running AI limits service: which tools are on, the checks and the latest readings.
//! Checks run on worker threads; every change bumps nothing the timer sees, only wakes the
//! window.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rune::Waker;
use work_time_quota::{Prefs, Reading, Tool, Tools, Why, capture};
use wt_shell::timer::Clock;

use super::copy::{self, ToolView};

/// Coming back to the window asks Codex again after this long. agy has no such refresh: its
/// maker asks other apps to run it only when the person does.
const CODEX_AGAIN_MS: i64 = 10 * 60_000;
/// How often the file Claude Code's status line writes is looked at.
const CLAUDE_LOOK_MS: i64 = 5_000;

struct Slot {
    reading: Reading,
    checking: bool,
    /// On the caller's clock, the one the next look is measured by.
    checked_at: Option<i64>,
    /// Moves when the tool is switched, so a check still running for the old switch is dropped.
    turn: u64,
}

impl Default for Slot {
    fn default() -> Self {
        Slot {
            reading: Err(Why::NotChecked),
            checking: false,
            checked_at: None,
            turn: 0,
        }
    }
}

struct Shared {
    prefs: Prefs,
    slots: [Slot; 3],
    error: Option<String>,
}

struct Inner {
    dir: PathBuf,
    tools: Tools,
    clock: Clock,
    /// This program, for Claude Code's setting.
    program: PathBuf,
    shared: Mutex<Shared>,
    waker: Mutex<Option<Waker>>,
}

/// Cheap to clone; every clone is the same service.
#[derive(Clone)]
pub struct Limits(Arc<Inner>);

impl std::fmt::Debug for Limits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Limits").finish_non_exhaustive()
    }
}

impl Limits {
    /// The person's own tools, with the switches kept in `data_dir`.
    pub fn local(data_dir: &Path, clock: Clock) -> Self {
        let program = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_else(|| "work-time".into());
        Self::new(data_dir, clock, Tools::system(), program)
    }

    pub fn new(data_dir: &Path, clock: Clock, tools: Tools, program: PathBuf) -> Self {
        Limits(Arc::new(Inner {
            dir: data_dir.to_path_buf(),
            tools,
            clock,
            program,
            shared: Mutex::new(Shared {
                prefs: Prefs::load(data_dir),
                slots: Default::default(),
                error: None,
            }),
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

    pub fn is_on(&self, tool: Tool) -> bool {
        self.shared().prefs.on(tool)
    }

    pub fn view(&self, now: i64) -> (Vec<ToolView>, Option<String>) {
        let s = self.shared();
        let tools = Tool::ALL
            .iter()
            .map(|&t| {
                let slot = &s.slots[t as usize];
                copy::tool_view(
                    t,
                    s.prefs.on(t),
                    slot.checking,
                    &slot.reading,
                    slot.checked_at,
                    now,
                )
            })
            .collect();
        (tools, s.error.clone())
    }

    /// Switching a tool on is the person asking for its limits, so it is checked at once.
    /// Switching it off forgets its reading and ends a check still running.
    pub fn set_on(&self, tool: Tool, on: bool, now: i64) {
        {
            let mut s = self.shared();
            s.error = None;
            if s.prefs.set(tool, on).is_err() {
                s.error = Some(copy::NOT_SAVED.into());
                return;
            }
            let slot = &mut s.slots[tool as usize];
            *slot = Slot {
                turn: slot.turn + 1,
                ..Slot::default()
            };
        }
        if on {
            self.check(tool, now);
        }
    }

    /// "Check now".
    pub fn check_all(&self, now: i64) {
        for tool in Tool::ALL {
            self.check(tool, now);
        }
    }

    pub fn came_back(&self, now: i64) {
        let last = self.shared().slots[Tool::Codex as usize].checked_at;
        if last.is_none_or(|at| !(0..CODEX_AGAIN_MS).contains(&(now - at))) {
            self.check(Tool::Codex, now);
        }
    }

    /// Claude Code writes when it has news; this only looks at the file.
    pub fn follow_claude(&self, now: i64) {
        let last = self.shared().slots[Tool::Claude as usize].checked_at;
        if last.is_none_or(|at| !(0..CLAUDE_LOOK_MS).contains(&(now - at))) {
            self.check(Tool::Claude, now);
        }
    }

    /// Reads one tool that is on, unless a check of it is running.
    fn check(&self, tool: Tool, now: i64) {
        let turn = {
            let mut s = self.shared();
            let on = s.prefs.on(tool);
            let slot = &mut s.slots[tool as usize];
            if !on || slot.checking {
                return;
            }
            slot.checking = true;
            slot.checked_at = Some(now);
            slot.turn
        };
        let me = self.clone();
        let started = std::thread::Builder::new()
            .name("ai-limits".into())
            .spawn(move || {
                let Inner {
                    dir, tools, clock, ..
                } = &*me.0;
                let wanted = || me.shared().slots[tool as usize].turn == turn;
                let reading = match tool {
                    Tool::Codex => tools.codex(dir, || clock(), &wanted),
                    Tool::Claude => capture::read(dir),
                    Tool::Agy => tools.agy(dir, || clock(), &wanted),
                };
                me.arrived(tool, turn, reading);
            });
        if started.is_err() {
            self.arrived(tool, turn, Err(Why::Unreadable));
        }
    }

    fn arrived(&self, tool: Tool, turn: u64, reading: Reading) {
        {
            let mut s = self.shared();
            let slot = &mut s.slots[tool as usize];
            if slot.turn != turn {
                return;
            }
            slot.checking = false;
            if tool == Tool::Claude && slot.reading == reading {
                return;
            }
            slot.reading = reading;
        }
        self.wake();
    }

    /// What the person adds to Claude Code's settings.
    pub fn claude_setting(&self) -> String {
        capture::setting(&self.0.program, cfg!(windows))
    }
}
