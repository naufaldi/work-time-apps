//! US-122 compact (mini) window: one primary action over the same engine, plus window upkeep.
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
    /// Set while one open is building the window, so a concurrent open never builds a second.
    creating: std::sync::atomic::AtomicBool,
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
            creating: std::sync::atomic::AtomicBool::new(false),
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

/// Clears the creating flag when the building open returns, however it returns.
struct Creating<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for Creating<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Shows the one mini window, creating it on first use. Never makes a second one: only the open
/// that claims the creating flag builds; a concurrent open (tray and header at once) returns and
/// the window it asked for appears from the first. No lock is held across the OS calls.
pub fn open(app: &tauri::AppHandle) -> CmdResult<()> {
    use std::sync::atomic::Ordering;
    use tauri::Manager;
    if let Some(w) = app.get_webview_window(LABEL) {
        reveal(&w);
        return Ok(());
    }
    let prefs = app.try_state::<MiniPrefs>().ok_or_else(|| {
        crate::model::CommandError::Storage("mini window settings are unavailable".into())
    })?;
    if prefs
        .creating
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(());
    }
    let _creating = Creating(&prefs.creating);
    if let Some(w) = app.get_webview_window(LABEL) {
        reveal(&w);
        return Ok(());
    }
    let built =
        tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("index.html".into()))
            .title("Work Time · mini")
            .inner_size(320.0, 188.0)
            .resizable(false)
            .maximizable(false)
            .always_on_top(prefs.view().always_on_top)
            .build();
    match built {
        Ok(w) => {
            let _ = w.set_focus();
            Ok(())
        }
        Err(e) => Err(crate::model::CommandError::NotAllowed(format!(
            "The mini window couldn't open: {e}"
        ))),
    }
}

/// From the tray: builds off the menu-event handler (Tauri warns window creation inside event
/// handlers can deadlock on Windows) and tells the person when it fails.
pub fn open_from_tray(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = open(&app) {
            use tauri_plugin_notification::NotificationExt;
            let _ = app
                .notification()
                .builder()
                .title("Work Time")
                .body(e.to_string())
                .show();
            crate::shell::show_main(&app);
        }
    });
}

fn reveal(w: &tauri::WebviewWindow) {
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
}

/// Applies the setting to the open window first; saves only what the OS accepted, and puts the
/// window back if the save fails, so the switch, the window and the file never disagree.
pub fn set_always_on_top(app: &tauri::AppHandle, on: bool) -> CmdResult<MiniView> {
    use tauri::Manager;
    let prefs = app.try_state::<MiniPrefs>().ok_or_else(|| {
        crate::model::CommandError::Storage("mini window settings are unavailable".into())
    })?;
    let window = app.get_webview_window(LABEL);
    if let Some(w) = &window {
        w.set_always_on_top(on).map_err(|e| {
            crate::model::CommandError::NotAllowed(format!("Always on top isn't available: {e}"))
        })?;
    }
    match prefs.save_always_on_top(on) {
        Ok(view) => Ok(view),
        Err(e) => {
            if let Some(w) = &window {
                let _ = w.set_always_on_top(!on);
            }
            Err(e)
        }
    }
}
