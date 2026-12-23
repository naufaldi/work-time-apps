//! Desktop notifications: what each alert says, the per-computer on/off switch, and the
//! delivery boundary. Sending through the operating system and reading its permission state
//! belong to the desktop shell; this module decides the words and records what happened.
//!
//! The engine decides which alerts exist and claims each key at most once. This module only
//! turns them into notifications. Turning notifications off sends nothing and records the
//! alert as `off`, so turning them back on never replays an old alert.
use serde::{Deserialize, Serialize};

use crate::model::{Alert, CmdResult, CommandError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertMessage {
    pub title: &'static str,
    pub body: String,
    pub silent: bool,
}

pub fn alert_message(alert: &Alert) -> AlertMessage {
    match alert {
        Alert::FocusDone { task_title, .. } => AlertMessage {
            title: "Focus done",
            body: match task_title {
                Some(t) => format!("+1 Pomodoro on {t}. Start break when you're ready."),
                None => "+1 Pomodoro. Start break when you're ready.".to_string(),
            },
            silent: false,
        },
        Alert::Reminder { .. } => AlertMessage {
            title: "Still outside the cycle",
            body: "Focus ended 5 minutes ago. Start break from the tray or the app.".to_string(),
            silent: true,
        },
        Alert::BreakOver { .. } => AlertMessage {
            title: "Break over",
            body: "Start focus when you're ready.".to_string(),
            silent: false,
        },
        Alert::FocusStarted { .. } => AlertMessage {
            title: "Focus started",
            body: "25 minutes on the clock. Pause or finish from the tray or the app.".to_string(),
            silent: false,
        },
        Alert::BreakStarted { water: false, .. } => AlertMessage {
            title: "Break started",
            body: "5 minutes. You'll hear when it's over.".to_string(),
            silent: false,
        },
        Alert::BreakStarted { water: true, .. } => AlertMessage {
            title: "Break started · time for water",
            body: "5 minutes. Have a drink, then log it in Work Time.".to_string(),
            silent: false,
        },
        Alert::WaterDue { .. } => AlertMessage {
            title: "Time for water",
            body: "Have a drink, then log it or skip it in Work Time.".to_string(),
            silent: false,
        },
    }
}

/// The message "Send a test" shows.
pub fn test_message() -> AlertMessage {
    AlertMessage {
        title: "Notifications are on",
        body: "Work Time will alert you here for focus, breaks and water.".to_string(),
        silent: false,
    }
}

/// Where an alert goes once the engine has claimed it.
pub trait Notifier {
    fn show(&self, message: &AlertMessage) -> Result<(), String>;
}

/// Sends each claimed alert, or none while notifications are off. Returns the result to record
/// for each key: `sent`, `failed` or `off`.
pub fn dispatch(
    alerts: &[Alert],
    enabled: bool,
    notifier: &dyn Notifier,
) -> Vec<(String, &'static str)> {
    alerts
        .iter()
        .map(|alert| {
            let result = if !enabled {
                "off"
            } else if notifier.show(&alert_message(alert)).is_ok() {
                "sent"
            } else {
                "failed"
            };
            (alert.key().to_string(), result)
        })
        .collect()
}

const PREFS_FILE: &str = "notifications.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PrefsFile {
    enabled: bool,
}

/// Per-computer switch, kept beside the profiles so it works signed out and for every account.
/// On by default: focus and break alerts were always sent (product D8).
pub struct NotifyPrefs {
    path: std::path::PathBuf,
    enabled: std::sync::Mutex<bool>,
}

impl NotifyPrefs {
    /// Reads `<base>/notifications.json`; a missing or unreadable file means on.
    pub fn load(base: &std::path::Path) -> Self {
        let path = base.join(PREFS_FILE);
        let enabled = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<PrefsFile>(&b).ok())
            .map(|p| p.enabled)
            .unwrap_or(true);
        Self {
            path,
            enabled: std::sync::Mutex::new(enabled),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.lock().map(|v| *v).unwrap_or(true)
    }

    /// Saves first and changes the live value only once the file holds it.
    pub fn set_enabled(&self, enabled: bool) -> CmdResult<()> {
        let bytes = serde_json::to_vec(&PrefsFile { enabled })?;
        std::fs::write(&self.path, bytes).map_err(|e| {
            CommandError::Storage(format!("couldn't save the notification setting: {e}"))
        })?;
        if let Ok(mut v) = self.enabled.lock() {
            *v = enabled;
        }
        Ok(())
    }
}

/// What the operating system says about Work Time's notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OsPermission {
    Granted,
    Denied,
    /// macOS hasn't asked yet; asking shows its prompt.
    NotDetermined,
    /// This build can't read the state (a development build, or no API on this OS).
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyView {
    pub enabled: bool,
    /// `macos`, `windows` or `other`.
    pub platform: &'static str,
    pub permission: OsPermission,
    /// True only where the OS has a prompt to show (macOS, not yet asked).
    pub can_request: bool,
    pub can_open_settings: bool,
    /// The system takes alerts but hides their banner and sound (Windows Do not disturb).
    pub do_not_disturb: bool,
    /// Why the state is what it is, in words a person can act on.
    pub detail: Option<String>,
}

pub const PLATFORM: &str = if cfg!(target_os = "macos") {
    "macos"
} else if cfg!(target_os = "windows") {
    "windows"
} else {
    "other"
};

pub fn view(enabled: bool, permission: OsPermission, detail: Option<String>) -> NotifyView {
    NotifyView {
        enabled,
        platform: PLATFORM,
        permission,
        can_request: PLATFORM == "macos" && permission == OsPermission::NotDetermined,
        can_open_settings: PLATFORM != "other",
        do_not_disturb: false,
        detail,
    }
}
