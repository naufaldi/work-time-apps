use tauri::AppHandle;

use crate::model::Alert;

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
    }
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
    use std::path::MAIN_SEPARATOR as SEP;
    use tauri_winrt_notification::Toast;

    let exe = match tauri::utils::platform::current_exe() {
        Ok(exe) => exe,
        Err(e) => return Some(Err(e.to_string())),
    };
    let curr_dir = exe
        .parent()
        .map(|dir| dir.display().to_string())
        .unwrap_or_default();
    let is_dev = curr_dir.ends_with(format!("{SEP}target{SEP}debug").as_str())
        || curr_dir.ends_with(format!("{SEP}target{SEP}release").as_str());
    let app_id = if is_dev {
        Toast::POWERSHELL_APP_ID.to_string()
    } else {
        app.config().identifier.clone()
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
