//! US-122 compact (mini) window: one primary action over the same engine, and its per-computer preference.
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::model::{Alert, CmdResult, Phase};

/// The one action the mini window offers for a phase. Break has none: it runs its full 5 minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PrimaryAction {
    StartFocus,
    Pause,
    Resume,
    StartBreak,
    /// The keep/discard prompt lives in the main window.
    ShowMain,
}

pub fn primary_action(phase: &Phase) -> Option<PrimaryAction> {
    match phase {
        Phase::Idle | Phase::BreakOver { .. } => Some(PrimaryAction::StartFocus),
        Phase::Focus {
            paused_since: None, ..
        } => Some(PrimaryAction::Pause),
        Phase::Focus { .. } => Some(PrimaryAction::Resume),
        Phase::FocusOver { .. } => Some(PrimaryAction::StartBreak),
        Phase::GapPending { .. } => Some(PrimaryAction::ShowMain),
        Phase::Break { .. } => None,
    }
}

/// What a mini-window click did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PrimaryOutcome {
    pub alerts: Vec<Alert>,
    pub show_main: bool,
}

/// Applies the action the button showed (`shown`) only while it is still the phase's primary
/// action, checked after reconciling at `now`. A double click or a click on a stale label
/// returns with nothing changed, so it can never start a second run, skip a break or toggle
/// pause back.
pub fn run_primary(e: &mut Engine, now: i64, shown: PrimaryAction) -> CmdResult<PrimaryOutcome> {
    let mut alerts = e.tick(now)?;
    let action = primary_action(&e.phase()?).filter(|current| *current == shown);
    let mut out = PrimaryOutcome::default();
    match action {
        Some(PrimaryAction::StartFocus) => alerts.extend(e.start_focus(now, None)?),
        Some(PrimaryAction::Pause) => alerts.extend(e.pause(now)?),
        Some(PrimaryAction::Resume) => alerts.extend(e.resume(now)?),
        Some(PrimaryAction::StartBreak) => alerts.extend(e.start_break(now)?),
        Some(PrimaryAction::ShowMain) => out.show_main = true,
        None => {}
    }
    out.alerts = alerts;
    Ok(out)
}

pub const LABEL: &str = "mini";
const PREFS_FILE: &str = "mini-window.json";

/// Per-computer window preference, kept beside the profiles rather than in a profile's data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MiniView {
    pub always_on_top: bool,
}

pub struct MiniPrefs {
    path: std::path::PathBuf,
    view: std::sync::Mutex<MiniView>,
}

impl MiniPrefs {
    /// Reads `<base>/mini-window.json`; a missing or unreadable file means the defaults.
    pub fn load(base: &std::path::Path) -> Self {
        let path = base.join(PREFS_FILE);
        let view = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path,
            view: std::sync::Mutex::new(view),
        }
    }

    pub fn view(&self) -> MiniView {
        self.view.lock().map(|v| *v).unwrap_or_default()
    }

    pub fn save_always_on_top(&self, on: bool) -> CmdResult<MiniView> {
        let next = MiniView { always_on_top: on };
        let bytes = serde_json::to_vec(&next)?;
        std::fs::write(&self.path, bytes).map_err(|e| {
            crate::model::CommandError::Storage(format!(
                "couldn't save the mini window setting: {e}"
            ))
        })?;
        if let Ok(mut v) = self.view.lock() {
            *v = next;
        }
        Ok(next)
    }
}
