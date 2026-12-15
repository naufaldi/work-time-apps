use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_notification::NotificationExt;

use crate::engine::Engine;
use crate::model::{Alert, CmdResult, CommandError, Snapshot};

pub const SNAPSHOT_EVENT: &str = "timer://snapshot";
pub const CONFIRM_QUIT_EVENT: &str = "app://confirm-quit";

pub struct Clock {
    offset_ms: AtomicI64,
}

impl Clock {
    fn new() -> Self {
        let offset = if cfg!(feature = "e2e-clock") {
            std::env::var("WORK_TIME_E2E_CLOCK_OFFSET_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        } else {
            0
        };
        Self {
            offset_ms: AtomicI64::new(offset),
        }
    }

    pub fn now(&self) -> i64 {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        wall + self.offset_ms.load(Ordering::SeqCst)
    }

    #[cfg(feature = "e2e-clock")]
    pub fn advance(&self, ms: i64) -> i64 {
        self.offset_ms.fetch_add(ms, Ordering::SeqCst) + ms
    }
}

pub struct AppState {
    pub engine: Mutex<Engine>,
    pub clock: Clock,
    pub exiting: AtomicBool,
}

struct TrayItems {
    primary: MenuItem<tauri::Wry>,
    secondary: MenuItem<tauri::Wry>,
}

#[cfg(target_os = "windows")]
struct TrayIcons {
    base: tauri::image::Image<'static>,
    badge: tauri::image::Image<'static>,
    showing_badge: AtomicBool,
}

fn lock_err() -> CommandError {
    CommandError::Storage("timer engine is unavailable".into())
}

/// Applies one input to the engine, then notifies, updates the tray and broadcasts,
/// all after the engine lock is released.
pub fn apply<F>(app: &AppHandle, f: F) -> CmdResult<Snapshot>
where
    F: FnOnce(&mut Engine, i64) -> CmdResult<Vec<Alert>>,
{
    let state = app.state::<AppState>();
    let now = state.clock.now();
    let (alerts, snap) = {
        let mut engine = state.engine.lock().map_err(|_| lock_err())?;
        let alerts = f(&mut engine, now)?;
        (alerts, engine.snapshot(now)?)
    };
    deliver(app, &alerts);
    publish(app, &snap);
    Ok(snap)
}

fn deliver(app: &AppHandle, alerts: &[Alert]) {
    for alert in alerts {
        let message = crate::notify::alert_message(alert);
        let ok = if message.silent {
            match crate::notify::show_silent_reminder(app, message.title, &message.body) {
                Some(result) => result.is_ok(),
                None => app
                    .notification()
                    .builder()
                    .title(message.title)
                    .body(message.body)
                    .silent()
                    .show()
                    .is_ok(),
            }
        } else {
            app.notification()
                .builder()
                .title(message.title)
                .body(message.body)
                .show()
                .is_ok()
        };
        let result = if ok { "sent" } else { "failed" };
        let state = app.state::<AppState>();
        if let Ok(engine) = state.engine.lock() {
            let _ = engine.record_alert_result(alert.key(), result);
        };
    }
}

fn fmt_clock(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn fmt_since(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("+{}:{:02}", s / 60, s % 60)
}

fn publish(app: &AppHandle, snap: &Snapshot) {
    let _ = app.emit(SNAPSHOT_EVENT, snap);
    let (title, tip, primary, secondary): (String, String, (&str, bool), (&str, bool)) =
        match snap.phase {
            "focus" if snap.paused => {
                let c = fmt_clock(snap.remaining_ms.unwrap_or(0));
                (
                    format!("Paused {c}"),
                    format!("Focus paused · {c} left"),
                    ("Resume", true),
                    ("Finish now (partial)", true),
                )
            }
            "focus" => {
                let c = fmt_clock(snap.remaining_ms.unwrap_or(0));
                (
                    c.clone(),
                    format!("Focus · {c} left"),
                    ("Pause", true),
                    ("Finish now (partial)", true),
                )
            }
            "focusOver" => {
                let since = fmt_since(snap.now_ms - snap.gap_start_ms.unwrap_or(snap.now_ms));
                let badge = if snap.badge { " ●" } else { "" };
                (
                    format!("{since}{badge}"),
                    format!(
                        "Focus done · {since} since focus ended{}",
                        if snap.badge { " · break waiting" } else { "" }
                    ),
                    ("Start break", true),
                    ("Start focus", true),
                )
            }
            "break" => {
                let c = fmt_clock(snap.remaining_ms.unwrap_or(0));
                (
                    format!("Break {c}"),
                    format!("Break · {c} left"),
                    ("On break", false),
                    ("Start focus", false),
                )
            }
            "gapPending" => (
                "Away?".into(),
                "Answer keep or discard in the app".into(),
                ("Keep or discard…", true),
                ("Start focus", false),
            ),
            _ => (
                String::new(),
                "Work Time · ready".into(),
                ("Start focus", true),
                ("Finish now (partial)", false),
            ),
        };
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_title(Some(title.as_str()));
        let _ = tray.set_tooltip(Some(tip.as_str()));
    }
    #[cfg(target_os = "windows")]
    update_tray_icon(app, crate::tray::tray_icon_kind(snap));
    if let Some(items) = app.try_state::<TrayItems>() {
        let _ = items.primary.set_text(primary.0);
        let _ = items.primary.set_enabled(primary.1);
        let _ = items.secondary.set_text(secondary.0);
        let _ = items.secondary.set_enabled(secondary.1);
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Quit asks first during a focus (P7); every other phase quits right away.
pub fn request_quit(app: &AppHandle) {
    let in_focus = {
        let state = app.state::<AppState>();
        let Ok(engine) = state.engine.lock() else {
            return;
        };
        matches!(engine.phase(), Ok(crate::model::Phase::Focus { .. }))
    };
    if in_focus {
        show_main(app);
        let _ = app.emit(CONFIRM_QUIT_EVENT, ());
    } else {
        quit_now(app);
    }
}

pub fn quit_now(app: &AppHandle) {
    let _ = apply(app, |e, now| e.confirm_quit(now));
    app.state::<AppState>()
        .exiting
        .store(true, Ordering::SeqCst);
    app.exit(0);
}

fn on_tray_action(app: &AppHandle, id: &str) {
    let phase = app
        .state::<AppState>()
        .engine
        .lock()
        .ok()
        .and_then(|e| e.phase().ok());
    use crate::model::Phase;
    let result = match (id, phase) {
        ("primary", Some(Phase::Idle | Phase::BreakOver { .. })) => {
            apply(app, |e, n| e.start_focus(n, None))
        }
        (
            "primary",
            Some(Phase::Focus {
                paused_since: None, ..
            }),
        ) => apply(app, |e, n| e.pause(n)),
        ("primary", Some(Phase::Focus { .. })) => apply(app, |e, n| e.resume(n)),
        ("primary", Some(Phase::FocusOver { .. })) => {
            show_main(app);
            apply(app, |e, n| e.start_break(n))
        }
        ("primary", Some(Phase::GapPending { .. })) => {
            show_main(app);
            return;
        }
        ("secondary", Some(Phase::Focus { .. })) => apply(app, |e, n| e.finish(n)),
        ("secondary", Some(Phase::FocusOver { .. })) => apply(app, |e, n| e.start_focus(n, None)),
        ("show", _) => {
            show_main(app);
            return;
        }
        ("mini", _) => {
            crate::mini::open_from_tray(app);
            return;
        }
        ("quit", _) => {
            request_quit(app);
            return;
        }
        _ => return,
    };
    let _ = result;
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let primary = MenuItem::with_id(app, "primary", "Start focus", true, None::<&str>)?;
    let secondary = MenuItem::with_id(
        app,
        "secondary",
        "Finish now (partial)",
        false,
        None::<&str>,
    )?;
    let show = MenuItem::with_id(app, "show", "Show Work Time", true, None::<&str>)?;
    let mini = MenuItem::with_id(app, "mini", "Mini window", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &primary,
            &secondary,
            &PredefinedMenuItem::separator(app)?,
            &show,
            &mini,
            &quit,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Work Time · ready")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| on_tray_action(app, event.id().as_ref()));
    if let Some(icon) = app.default_window_icon() {
        let base =
            tauri::image::Image::new_owned(icon.rgba().to_vec(), icon.width(), icon.height());
        #[cfg(target_os = "windows")]
        {
            let badge = crate::tray::badge_icon(&base);
            app.manage(TrayIcons {
                base: base.clone(),
                badge,
                showing_badge: AtomicBool::new(false),
            });
        }
        builder = builder.icon(base);
    }
    builder.build(app)?;
    app.manage(TrayItems { primary, secondary });
    Ok(())
}

#[cfg(target_os = "windows")]
fn update_tray_icon(app: &AppHandle, kind: crate::tray::TrayIconKind) {
    use crate::tray::TrayIconKind;

    let Some(icons) = app.try_state::<TrayIcons>() else {
        return;
    };
    let show_badge = kind == TrayIconKind::Badge;
    if icons.showing_badge.load(Ordering::SeqCst) == show_badge {
        return;
    }
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    let image = if show_badge {
        icons.badge.clone()
    } else {
        icons.base.clone()
    };
    if tray.set_icon(Some(image)).is_ok() {
        icons.showing_badge.store(show_badge, Ordering::SeqCst);
    }
}

fn data_dir(app: &AppHandle) -> std::path::PathBuf {
    let base = std::env::var_os("WORK_TIME_DATA_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| app.path().app_data_dir().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    base
}

fn start_scheduler(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1000));
        if app.state::<AppState>().exiting.load(Ordering::SeqCst) {
            break;
        }
        let _ = apply(&app, |e, now| e.tick(now));
    });
}

pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let clock = Clock::new();
            let base = data_dir(&handle);
            std::fs::create_dir_all(&base)?;
            app.manage(crate::mini::MiniPrefs::load(&base));
            let store = Box::new(crate::auth::KeyringStore {
                service: handle.config().identifier.clone(),
            });
            let (session, dir) =
                crate::session::Session::load(base, crate::auth::AuthConfig::from_env(), store);
            app.manage(session);
            app.manage(crate::sync::SyncState::new(
                crate::sync::SyncConfig::from_env(),
            ));
            std::fs::create_dir_all(&dir)?;
            let now = clock.now();
            let mut engine = Engine::open(&dir.join("work-time.db"), now)
                .map_err(|e| Box::new(std::io::Error::other(e.to_string())))?;
            let alerts = engine
                .launch(now)
                .map_err(|e| Box::new(std::io::Error::other(e.to_string())))?;
            app.manage(AppState {
                engine: Mutex::new(engine),
                clock,
                exiting: AtomicBool::new(false),
            });
            #[cfg(feature = "e2e-clock")]
            app.add_capability(include_str!("../e2e/e2e-clock.json"))?;
            app.manage(crate::calendar::CalendarService::new(
                crate::calendar::CalendarConfig::from_env(),
                Box::new(crate::calendar::store::CalendarKeyring {
                    service: handle.config().identifier.clone(),
                }),
            ));
            build_tray(&handle)?;
            deliver(&handle, &alerts);
            crate::calendar::commands::start_refresher(handle.clone());
            crate::sync::app::start_worker(handle.clone());
            start_scheduler(handle);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" || window.label() == crate::mini::LABEL {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        });
    let builder = crate::commands::register(builder);
    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building Work Time");
    app.run(|app, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() && !app.state::<AppState>().exiting.load(Ordering::SeqCst) {
                api.prevent_exit();
                request_quit(app);
            }
        }
    });
}

pub fn clock_now(app: &AppHandle) -> i64 {
    app.state::<AppState>().clock.now()
}
