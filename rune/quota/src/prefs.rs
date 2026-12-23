//! Which tools the person switched on, per computer, in `<data>/ai-limits.json`. All off until
//! they say so, and off when the file can't be read.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Tool;

const FILE: &str = "ai-limits.json";

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct On {
    codex: bool,
    claude: bool,
    agy: bool,
}

#[derive(Debug)]
pub struct Prefs {
    path: PathBuf,
    on: [bool; 3],
}

impl Prefs {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let on: On = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Prefs {
            path,
            on: [on.codex, on.claude, on.agy],
        }
    }

    pub fn on(&self, tool: Tool) -> bool {
        self.on[tool as usize]
    }

    /// Saves first and changes the live value only once the file holds it.
    pub fn set(&mut self, tool: Tool, on: bool) -> std::io::Result<()> {
        let mut next = self.on;
        next[tool as usize] = on;
        let [codex, claude, agy] = next;
        std::fs::write(&self.path, serde_json::to_vec(&On { codex, claude, agy })?)?;
        self.on = next;
        Ok(())
    }
}
