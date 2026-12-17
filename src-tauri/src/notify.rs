//! Desktop notifications: what each alert says, the per-computer on/off switch, delivery, and
//! the operating system's own permission state.
//!
//! The engine decides which alerts exist and claims each key at most once. This module only
//! turns them into OS notifications. Turning notifications off sends nothing and records the
//! alert as `off`, so turning them back on never replays an old alert.
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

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
        detail,
    }
}

/// The OS state right now. Blocks briefly on macOS, so call it off the main thread.
pub fn os_permission(app: &AppHandle) -> (OsPermission, Option<String>) {
    platform::permission(app)
}

/// Shows the OS prompt where there is one (macOS, not yet asked), then reads the state again.
/// Windows has no prompt for desktop apps: it reads the state only.
pub fn request_permission(app: &AppHandle) -> (OsPermission, Option<String>) {
    platform::request(app)
}

pub fn open_settings(app: &AppHandle) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let url = match PLATFORM {
        "macos" => format!(
            "x-apple.systempreferences:com.apple.Notifications-Settings.extension?id={}",
            app.config().identifier
        ),
        "windows" => "ms-settings:notifications".to_string(),
        _ => {
            return Err(CommandError::NotAllowed(
                "This computer has no notification settings Work Time can open.".into(),
            ))
        }
    };
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| CommandError::NotAllowed(format!("Couldn't open notification settings: {e}")))
}

/// Sends through the OS. The quiet reminder goes out without sound on Windows and macOS.
pub struct NativeNotifier<'a>(pub &'a AppHandle);

impl Notifier for NativeNotifier<'_> {
    fn show(&self, message: &AlertMessage) -> Result<(), String> {
        use tauri_plugin_notification::NotificationExt;
        if message.silent {
            if let Some(result) = show_silent_reminder(self.0, message.title, &message.body) {
                return result;
            }
        }
        let builder = self
            .0
            .notification()
            .builder()
            .title(message.title)
            .body(message.body.clone());
        let builder = if message.silent {
            builder.silent()
        } else {
            builder
        };
        builder.show().map_err(|e| e.to_string())
    }
}

/// The toast identity this build sends with. A development binary has no installed identity, so
/// it borrows PowerShell's; the second value is true then.
#[cfg(target_os = "windows")]
fn windows_identity(app: &AppHandle) -> Result<(String, bool), String> {
    use std::path::MAIN_SEPARATOR as SEP;
    use tauri_winrt_notification::Toast;

    let exe = tauri::utils::platform::current_exe().map_err(|e| e.to_string())?;
    let curr_dir = exe
        .parent()
        .map(|dir| dir.display().to_string())
        .unwrap_or_default();
    let is_dev = curr_dir.ends_with(format!("{SEP}target{SEP}debug").as_str())
        || curr_dir.ends_with(format!("{SEP}target{SEP}release").as_str());
    Ok(if is_dev {
        (Toast::POWERSHELL_APP_ID.to_string(), true)
    } else {
        (app.config().identifier.clone(), false)
    })
}

/// Delivers the missed-focus reminder without sound on Windows and macOS.
///
/// `tauri-plugin-notification`'s `.silent()` only applies on iOS, and its desktop
/// path cannot explicitly request silence. Returns `None` on other desktops so the
/// caller can keep the plugin fallback.
#[cfg(target_os = "windows")]
pub fn show_silent_reminder(
    app: &AppHandle,
    title: &str,
    body: &str,
) -> Option<Result<(), String>> {
    use tauri_winrt_notification::Toast;

    let app_id = match windows_identity(app) {
        Ok((id, _)) => id,
        Err(e) => return Some(Err(e)),
    };
    let title = title.to_string();
    let body = body.to_string();
    let result = std::thread::Builder::new()
        .name("reminder-notification".into())
        .spawn(move || {
            let _ = Toast::new(&app_id)
                .title(&title)
                .text1("")
                .text2(&body)
                .sound(None)
                .show();
        })
        .map(|_| ())
        .map_err(|e| e.to_string());
    Some(result)
}

#[cfg(target_os = "macos")]
pub fn show_silent_reminder(
    app: &AppHandle,
    title: &str,
    body: &str,
) -> Option<Result<(), String>> {
    let bundle = if tauri::is_dev() {
        "com.apple.Terminal".to_string()
    } else {
        app.config().identifier.clone()
    };
    let title = title.to_string();
    let body = body.to_string();
    let result = std::thread::Builder::new()
        .name("reminder-notification".into())
        .spawn(move || {
            let _ = mac_notification_sys::set_application(&bundle);
            let _ = mac_notification_sys::send_notification(&title, None, &body, None);
        })
        .map(|_| ())
        .map_err(|e| e.to_string());
    Some(result)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn show_silent_reminder(
    _app: &AppHandle,
    _title: &str,
    _body: &str,
) -> Option<Result<(), String>> {
    None
}

#[cfg(target_os = "macos")]
mod platform {
    //! UNUserNotificationCenter holds the per-app "Allow notifications" switch in System
    //! Settings. It only works inside an installed .app bundle; a bare development binary has
    //! no bundle identity and would make the framework throw, so it is never called there.
    use std::ptr::NonNull;
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSBundle, NSError};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNNotificationSettings,
        UNUserNotificationCenter,
    };
    use tauri::AppHandle;

    use super::OsPermission;

    const DEV_BUILD: &str = "This development build has no app identity, so macOS can't report or ask for notification access. Install Work Time to check it.";

    fn bundled() -> bool {
        let bundle = NSBundle::mainBundle();
        bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
    }

    fn read() -> (OsPermission, Option<String>) {
        if !bundled() {
            return (OsPermission::Unknown, Some(DEV_BUILD.into()));
        }
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: the framework passes a valid settings object for the handler's duration.
            let status = unsafe { settings.as_ref() }.authorizationStatus();
            let _ = tx.send(status);
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .getNotificationSettingsWithCompletionHandler(&block);
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(UNAuthorizationStatus::NotDetermined) => (OsPermission::NotDetermined, None),
            Ok(UNAuthorizationStatus::Denied) => (
                OsPermission::Denied,
                Some("Notifications for Work Time are off in System Settings.".into()),
            ),
            Ok(_) => (OsPermission::Granted, None),
            Err(_) => (
                OsPermission::Unknown,
                Some("macOS didn't answer. Try again in a moment.".into()),
            ),
        }
    }

    pub fn permission(_app: &AppHandle) -> (OsPermission, Option<String>) {
        read()
    }

    pub fn request(_app: &AppHandle) -> (OsPermission, Option<String>) {
        let (state, detail) = read();
        if state != OsPermission::NotDetermined {
            return (state, detail);
        }
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |_granted: Bool, _error: *mut NSError| {
            let _ = tx.send(());
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                &block,
            );
        // The prompt waits for the person; read whatever they chose, or the state so far.
        let _ = rx.recv_timeout(Duration::from_secs(120));
        read()
    }
}

#[cfg(target_os = "windows")]
mod platform {
    //! Windows has no permission prompt for desktop apps: toasts are allowed unless the person,
    //! an administrator or the system turned them off. The toast notifier reports which.
    use tauri::AppHandle;
    use windows::core::HSTRING;
    use windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};

    use super::OsPermission;

    const DEV_BUILD: &str = "This development build sends through PowerShell's notification identity, so Windows can't report Work Time's own setting. Install Work Time to check it.";

    pub fn permission(app: &AppHandle) -> (OsPermission, Option<String>) {
        let id = match super::windows_identity(app) {
            Ok((_, true)) => return (OsPermission::Unknown, Some(DEV_BUILD.into())),
            Ok((id, false)) => Ok(id),
            Err(e) => Err(e),
        };
        let setting = id.and_then(|id| {
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id))
                .and_then(|n| n.Setting())
                .map_err(|e| e.to_string())
        });
        match setting {
            Ok(NotificationSetting::Enabled) => (OsPermission::Granted, None),
            Ok(NotificationSetting::DisabledForApplication) => (
                OsPermission::Denied,
                Some("Notifications for Work Time are off in Windows Settings.".into()),
            ),
            Ok(NotificationSetting::DisabledForUser) => (
                OsPermission::Denied,
                Some("All notifications are off in Windows Settings.".into()),
            ),
            Ok(NotificationSetting::DisabledByGroupPolicy) => (
                OsPermission::Denied,
                Some("Your organization turned notifications off on this computer.".into()),
            ),
            Ok(_) => (
                OsPermission::Denied,
                Some("Windows turned notifications off for Work Time.".into()),
            ),
            Err(_) => (
                OsPermission::Unknown,
                Some("Windows couldn't report the notification setting for this build.".into()),
            ),
        }
    }

    pub fn request(app: &AppHandle) -> (OsPermission, Option<String>) {
        permission(app)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod platform {
    use tauri::AppHandle;

    use super::OsPermission;

    const NO_API: &str = "This system has no notification permission Work Time can read.";

    pub fn permission(_app: &AppHandle) -> (OsPermission, Option<String>) {
        (OsPermission::Unknown, Some(NO_API.into()))
    }

    pub fn request(app: &AppHandle) -> (OsPermission, Option<String>) {
        permission(app)
    }
}
