use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::model::{CmdResult, GapAnswer, HistoryWeek, Snapshot};
use crate::shell::{apply, clock_now};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartFocusArgs {
    pub task_id: Option<String>,
    /// Category for the new session (P15); omitted means the default.
    pub category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskCreateArgs {
    pub title: String,
    pub estimate: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskDoneArgs {
    pub task_id: String,
    pub done: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskRenameArgs {
    pub task_id: String,
    pub title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskDeleteArgs {
    pub task_id: String,
}

/// The to-dos Start fresh offered, or the archived ones to restore (NAU-353).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskIdsArgs {
    pub task_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExtraFocusArgs {
    pub gap_id: String,
    pub minutes: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkSessionArgs {
    pub session_id: String,
    /// The to-do the finished session belongs to; omitted or null makes it untitled.
    pub task_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionCategoryArgs {
    pub session_id: String,
    pub category: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolveGapArgs {
    pub answer: GapAnswer,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryArgs {
    /// Local day, `YYYY-MM-DD`.
    pub day: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterLogArgs {
    pub kind: crate::water::WaterKind,
    /// The card being answered; omitted for a drink logged from the header or the Water tab.
    pub nudge_id: Option<String>,
    /// Log this saved serving; with neither this nor `ml`, the header's serving is logged.
    #[serde(default)]
    pub serving_id: Option<String>,
    /// Log this amount in ml instead of a serving.
    #[serde(default)]
    pub ml: Option<i64>,
    /// Optional label for an amount.
    #[serde(default)]
    pub name: Option<String>,
}

impl WaterLogArgs {
    pub fn drink(&self) -> crate::water::DrinkInput {
        crate::water::DrinkInput {
            serving_id: self.serving_id.clone(),
            ml: self.ml,
            name: self.name.clone(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterDrinkArgs {
    pub drink_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterServingsArgs {
    pub servings: Vec<crate::water::Serving>,
    pub default_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterTargetArgs {
    pub drinks: Option<i64>,
    pub ml: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterHoursArgs {
    /// Minutes after local midnight; both or neither.
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl WaterHoursArgs {
    pub fn window(&self) -> crate::model::CmdResult<Option<(i64, i64)>> {
        match (self.from, self.to) {
            (Some(a), Some(b)) => Ok(Some((a, b))),
            (None, None) => Ok(None),
            _ => Err(crate::model::CommandError::Invalid(
                "Work hours need a start and an end.".into(),
            )),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterSettingsArgs {
    pub enabled: bool,
    pub interval_min: i64,
    pub target: Option<i64>,
    pub timed_min: Option<i64>,
}

impl From<WaterSettingsArgs> for crate::water::WaterSettings {
    fn from(a: WaterSettingsArgs) -> Self {
        Self {
            enabled: a.enabled,
            interval_min: a.interval_min,
            target: a.target,
            timed_min: a.timed_min,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WaterUndoArgs {
    /// The just-logged drink the toast offered Undo for.
    pub drink_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SceneryArgs {
    pub scenery: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthStartArgs {
    pub mode: crate::auth::AuthMode,
}

#[tauri::command]
pub fn auth_state(app: AppHandle) -> crate::auth::AuthView {
    app.state::<crate::session::Session>().view()
}

#[tauri::command]
pub fn auth_start(app: AppHandle, args: AuthStartArgs) -> CmdResult<crate::auth::AuthView> {
    crate::session::start(&app, args.mode)
}

#[tauri::command]
pub fn auth_cancel(app: AppHandle) -> crate::auth::AuthView {
    crate::session::cancel(&app)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthSignOutArgs {
    pub delete_data: bool,
}

#[tauri::command]
pub fn auth_sign_out(app: AppHandle, args: AuthSignOutArgs) -> CmdResult<crate::auth::AuthView> {
    crate::session::sign_out(&app, args.delete_data)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SyncMergeArgs {
    pub accept: bool,
}

#[tauri::command]
pub fn sync_state(app: AppHandle) -> crate::sync::SyncView {
    crate::sync::app::view(&app)
}

#[tauri::command]
pub fn sync_now(app: AppHandle) -> crate::sync::SyncView {
    crate::sync::app::sync_now(&app)
}

#[tauri::command]
pub fn sync_merge_local(app: AppHandle, args: SyncMergeArgs) -> CmdResult<crate::sync::SyncView> {
    crate::sync::app::merge_local(&app, args.accept)
}

#[tauri::command]
pub fn get_snapshot(app: AppHandle) -> CmdResult<Snapshot> {
    apply(&app, |_, _| Ok(Vec::new()))
}

#[tauri::command]
pub fn start_focus(app: AppHandle, args: StartFocusArgs) -> CmdResult<Snapshot> {
    let snap = apply(&app, |e, now| {
        e.start_focus_in(now, args.task_id, args.category)
    })?;
    ask_os_once(&app);
    Ok(snap)
}

/// TRD: the app asks for notification access on the first focus start. Only macOS has a
/// prompt; it shows once, while access is still undecided and notifications are on.
fn ask_os_once(app: &AppHandle) {
    if crate::notify::PLATFORM != "macos" || !notifications_on(app) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if crate::notify::os_permission(&app).0 == crate::notify::OsPermission::NotDetermined {
            crate::notify::request_permission(&app);
        }
    });
}

fn notifications_on(app: &AppHandle) -> bool {
    app.try_state::<crate::notify::NotifyPrefs>()
        .map(|p| p.enabled())
        .unwrap_or(true)
}

fn notify_view(app: &AppHandle, ask: bool) -> crate::notify::NotifyView {
    let (permission, detail) = if ask {
        crate::notify::request_permission(app)
    } else {
        crate::notify::os_permission(app)
    };
    crate::notify::view(notifications_on(app), permission, detail)
}

/// The switch and what the operating system allows. Async: reading macOS state waits on it.
#[tauri::command]
pub async fn notifications_state(app: AppHandle) -> crate::notify::NotifyView {
    notify_view(&app, false)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationsSetArgs {
    pub enabled: bool,
}

/// Turning notifications on is the person asking for them, so macOS shows its prompt then if
/// it hasn't asked yet. Turning them off only saves the switch.
#[tauri::command]
pub async fn notifications_set(
    app: AppHandle,
    args: NotificationsSetArgs,
) -> CmdResult<crate::notify::NotifyView> {
    let prefs = app
        .try_state::<crate::notify::NotifyPrefs>()
        .ok_or_else(|| {
            crate::model::CommandError::Storage("notification settings are unavailable".into())
        })?;
    prefs.set_enabled(args.enabled)?;
    Ok(notify_view(&app, args.enabled))
}

/// "Allow in macOS": shows the system prompt where one exists, then reports the new state.
#[tauri::command]
pub async fn notifications_request(app: AppHandle) -> crate::notify::NotifyView {
    notify_view(&app, true)
}

#[tauri::command]
pub fn notifications_open_settings(app: AppHandle) -> CmdResult<()> {
    crate::notify::open_settings(&app)
}

/// Sends one test notification through the same path real alerts use.
#[tauri::command]
pub async fn notifications_test(app: AppHandle) -> CmdResult<()> {
    use crate::notify::Notifier;
    if !notifications_on(&app) {
        return Err(crate::model::CommandError::NotAllowed(
            "Turn notifications on first.".into(),
        ));
    }
    crate::notify::NativeNotifier(&app)
        .show(&crate::notify::test_message())
        .map_err(|e| crate::model::CommandError::NotAllowed(format!("The test didn't send: {e}")))
}

#[tauri::command]
pub fn pause(app: AppHandle) -> CmdResult<Snapshot> {
    apply(&app, |e, now| e.pause(now))
}

#[tauri::command]
pub fn resume(app: AppHandle) -> CmdResult<Snapshot> {
    apply(&app, |e, now| e.resume(now))
}

#[tauri::command]
pub fn finish(app: AppHandle) -> CmdResult<Snapshot> {
    apply(&app, |e, now| e.finish(now))
}

#[tauri::command]
pub fn start_break(app: AppHandle) -> CmdResult<Snapshot> {
    apply(&app, |e, now| e.start_break(now))
}

#[tauri::command]
pub fn set_extra_focus(app: AppHandle, args: ExtraFocusArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.set_extra_focus(&args.gap_id, args.minutes)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn link_session(app: AppHandle, args: LinkSessionArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.link_session(&args.session_id, args.task_id.as_deref())?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn set_session_category(app: AppHandle, args: SessionCategoryArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.set_session_category(&args.session_id, &args.category)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn resolve_gap(app: AppHandle, args: ResolveGapArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| e.resolve_gap(now, args.answer))
}

#[tauri::command]
pub fn task_create(app: AppHandle, args: TaskCreateArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.task_create(now, &args.title, args.estimate)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn task_set_done(app: AppHandle, args: TaskDoneArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.task_set_done(now, &args.task_id, args.done)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn task_rename(app: AppHandle, args: TaskRenameArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.task_rename(&args.task_id, &args.title)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn task_delete(app: AppHandle, args: TaskDeleteArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.task_delete(&args.task_id)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn tasks_archive(app: AppHandle, args: TaskIdsArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.tasks_archive(now, &args.task_ids)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn tasks_restore(app: AppHandle, args: TaskIdsArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.tasks_restore(&args.task_ids)?;
        Ok(Vec::new())
    })
}

/// Reads the active profile's history under the engine lock, so a profile switch can't mix data.
#[tauri::command]
pub fn history_query(app: AppHandle, args: HistoryArgs) -> CmdResult<HistoryWeek> {
    let state = app.state::<crate::shell::AppState>();
    let now = state.clock.now();
    let engine = state
        .engine
        .lock()
        .map_err(|_| crate::model::CommandError::Storage("timer engine is unavailable".into()))?;
    engine.history(&args.day, now)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportArgs {
    pub format: crate::export::ExportFormat,
}

/// US-121: saves the active profile's work to the Downloads folder. The data is read under the
/// engine lock, so a profile switch can't mix two accounts in one file.
#[tauri::command]
pub async fn export_data(
    app: AppHandle,
    args: ExportArgs,
) -> CmdResult<crate::export::SavedExport> {
    use crate::model::CommandError;
    let export = {
        let state = app.state::<crate::shell::AppState>();
        let now = state.clock.now();
        let engine = state
            .engine
            .lock()
            .map_err(|_| CommandError::Storage("timer engine is unavailable".into()))?;
        engine.export(args.format, now)?
    };
    let dir = app.path().download_dir().map_err(|_| {
        CommandError::NotFound("Couldn't find your Downloads folder, so nothing was saved.".into())
    })?;
    let path = crate::export::save(&dir, &export).map_err(|e| {
        CommandError::Storage(format!("Couldn't save the export in Downloads ({e})."))
    })?;
    Ok(crate::export::SavedExport {
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(export.file_name),
        folder: dir.display().to_string(),
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountDeleteArgs {
    /// The unsynced count the person was shown when they confirmed.
    pub confirmed_pending: i64,
}

/// US-131: deletes the signed-in account's data on the sync service and this computer. Runs off
/// the main thread, so the window stays responsive while the service answers. Nothing is sent
/// unless this computer still holds exactly the count the person confirmed.
#[tauri::command]
pub async fn account_delete(
    app: AppHandle,
    args: AccountDeleteArgs,
) -> CmdResult<crate::auth::AuthView> {
    crate::sync::app::delete_account_everywhere(&app, args.confirmed_pending)
}

#[tauri::command]
pub fn water_log(app: AppHandle, args: WaterLogArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.water_drink(now, args.kind, args.nudge_id.as_deref(), &args.drink())?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn water_remove(app: AppHandle, args: WaterDrinkArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.water_remove(now, &args.drink_id)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn water_restore(app: AppHandle, args: WaterDrinkArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.water_restore(now, &args.drink_id)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn water_servings(app: AppHandle, args: WaterServingsArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.water_servings(args.servings, &args.default_id)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn water_target(app: AppHandle, args: WaterTargetArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.water_target(args.drinks, args.ml)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn water_hours(app: AppHandle, args: WaterHoursArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.water_hours(args.window()?)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn water_settings(app: AppHandle, args: WaterSettingsArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.water_settings(now, args.into())?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn set_scenery(app: AppHandle, args: SceneryArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, _| {
        e.set_scenery(&args.scenery)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn water_undo(app: AppHandle, args: WaterUndoArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| {
        e.water_undo(now, &args.drink_id)?;
        Ok(Vec::new())
    })
}

#[tauri::command]
pub fn request_quit(app: AppHandle) {
    crate::shell::request_quit(&app);
}

#[tauri::command]
pub fn confirm_quit(app: AppHandle) {
    crate::shell::quit_now(&app);
}

#[tauri::command]
pub fn hide_window(window: tauri::WebviewWindow) {
    let _ = window.hide();
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MiniPrimaryArgs {
    /// The action the mini window's button showed when it was pressed.
    pub shown: crate::mini::PrimaryAction,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MiniOnTopArgs {
    pub always_on_top: bool,
}

/// Async so the window is built off the main thread (Tauri: sync commands creating windows can
/// deadlock on Windows).
#[tauri::command]
pub async fn mini_open(app: AppHandle) -> CmdResult<()> {
    crate::mini::open(&app)
}

#[tauri::command]
pub fn mini_primary(app: AppHandle, args: MiniPrimaryArgs) -> CmdResult<Snapshot> {
    let mut show_main = false;
    let snap = apply(&app, |e, now| {
        let out = crate::mini::run_primary(e, now, args.shown)?;
        show_main = out.show_main;
        Ok(out.alerts)
    })?;
    if show_main {
        crate::shell::show_main(&app);
    }
    Ok(snap)
}

#[tauri::command]
pub fn mini_show_main(app: AppHandle) {
    crate::shell::show_main(&app);
}

#[tauri::command]
pub fn mini_state(app: AppHandle) -> crate::mini::MiniView {
    app.try_state::<crate::mini::MiniPrefs>()
        .map(|p| p.view())
        .unwrap_or_default()
}

#[tauri::command]
pub fn mini_set_on_top(app: AppHandle, args: MiniOnTopArgs) -> CmdResult<crate::mini::MiniView> {
    crate::mini::set_always_on_top(&app, args.always_on_top)
}

#[cfg(feature = "e2e-clock")]
#[tauri::command]
pub fn e2e_advance_clock(app: AppHandle, ms: i64) -> CmdResult<Snapshot> {
    // Moves the clock as if the app stayed awake: ticks at least every 15 s, like the scheduler.
    let state = app.state::<crate::shell::AppState>();
    let mut left = ms.max(0);
    while left > 0 {
        let step = left.min(15_000);
        state.clock.advance(step);
        left -= step;
        apply(&app, |e, now| e.tick(now))?;
    }
    apply(&app, |e, now| e.tick(now))
}

pub fn register(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    let _ = clock_now;
    #[cfg(feature = "e2e-clock")]
    let builder = builder.invoke_handler(tauri::generate_handler![
        get_snapshot,
        start_focus,
        pause,
        resume,
        finish,
        start_break,
        set_extra_focus,
        link_session,
        set_session_category,
        resolve_gap,
        task_create,
        task_set_done,
        task_rename,
        task_delete,
        tasks_archive,
        tasks_restore,
        history_query,
        water_log,
        water_settings,
        water_undo,
        water_remove,
        water_restore,
        water_servings,
        water_target,
        water_hours,
        set_scenery,
        request_quit,
        confirm_quit,
        hide_window,
        auth_state,
        auth_start,
        auth_cancel,
        auth_sign_out,
        crate::calendar::commands::calendar_state,
        crate::calendar::commands::calendar_connect,
        crate::calendar::commands::calendar_cancel,
        crate::calendar::commands::calendar_disconnect,
        crate::calendar::commands::calendar_refresh,
        sync_state,
        sync_now,
        sync_merge_local,
        mini_open,
        mini_primary,
        mini_show_main,
        mini_state,
        mini_set_on_top,
        export_data,
        account_delete,
        notifications_state,
        notifications_set,
        notifications_request,
        notifications_open_settings,
        notifications_test,
        e2e_advance_clock
    ]);
    #[cfg(not(feature = "e2e-clock"))]
    let builder = builder.invoke_handler(tauri::generate_handler![
        get_snapshot,
        start_focus,
        pause,
        resume,
        finish,
        start_break,
        set_extra_focus,
        link_session,
        set_session_category,
        resolve_gap,
        task_create,
        task_set_done,
        task_rename,
        task_delete,
        tasks_archive,
        tasks_restore,
        history_query,
        water_log,
        water_settings,
        water_undo,
        water_remove,
        water_restore,
        water_servings,
        water_target,
        water_hours,
        set_scenery,
        request_quit,
        confirm_quit,
        hide_window,
        auth_state,
        auth_start,
        auth_cancel,
        auth_sign_out,
        crate::calendar::commands::calendar_state,
        crate::calendar::commands::calendar_connect,
        crate::calendar::commands::calendar_cancel,
        crate::calendar::commands::calendar_disconnect,
        crate::calendar::commands::calendar_refresh,
        sync_state,
        sync_now,
        sync_merge_local,
        mini_open,
        mini_primary,
        mini_show_main,
        mini_state,
        mini_set_on_top,
        export_data,
        account_delete,
        notifications_state,
        notifications_set,
        notifications_request,
        notifications_open_settings,
        notifications_test
    ]);
    builder
}
