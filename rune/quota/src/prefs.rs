//! Which tools the person switched on, per computer, in `<data>/ai-limits.json`. All off until
//! they say so, and off when the file can't be read.
//!
//! Claude Code's status line command is another process that reads this file, so a switch and
//! what that command keeps take turns through [`turn`].

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{Tool, capture};

const FILE: &str = "ai-limits.json";
const TURN: &str = "ai-limits.lock";
const TURN_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct On {
    codex: bool,
    claude: bool,
    agy: bool,
    /// Moves at every Claude switch, so a status line call from before one keeps nothing.
    claude_turn: u64,
}

#[derive(Debug)]
pub struct Prefs {
    dir: PathBuf,
    on: On,
}

impl Prefs {
    pub fn load(dir: &Path) -> Self {
        let on = std::fs::read(dir.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Prefs {
            dir: dir.to_path_buf(),
            on,
        }
    }

    pub fn on(&self, tool: Tool) -> bool {
        match tool {
            Tool::Codex => self.on.codex,
            Tool::Claude => self.on.claude,
            Tool::Agy => self.on.agy,
        }
    }

    /// Which switching-on of Claude this is, while it is on.
    pub(crate) fn claude_turn(&self) -> Option<u64> {
        self.on.claude.then_some(self.on.claude_turn)
    }

    /// Saves first and changes the live value only once the file holds it. Switching Claude
    /// either way deletes what it sent; when that fails nothing is switched.
    pub fn set(&mut self, tool: Tool, on: bool) -> io::Result<()> {
        let mut next = self.on;
        let _turn = turn(&self.dir)?;
        match tool {
            Tool::Codex => next.codex = on,
            Tool::Claude => {
                next.claude = on;
                next.claude_turn += 1;
                capture::forget(&self.dir)?;
            }
            Tool::Agy => next.agy = on,
        }
        replace(&self.dir, FILE, &serde_json::to_vec(&next)?)?;
        self.on = next;
        Ok(())
    }
}

/// Holds the one turn to change the switches or what Claude Code sent, across processes, until
/// the file is dropped.
pub(crate) fn turn(dir: &Path) -> io::Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(TURN))?;
    let by = Instant::now() + TURN_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) if Instant::now() >= by => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// Puts `bytes` in the file whole, so no reader ever sees half of it. Needs the [`turn`].
pub(crate) fn replace(dir: &Path, file: &str, bytes: &[u8]) -> io::Result<()> {
    let draft = dir.join(format!("{file}.new"));
    std::fs::write(&draft, bytes)
        .and_then(|()| std::fs::rename(&draft, dir.join(file)))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&draft);
        })
}
