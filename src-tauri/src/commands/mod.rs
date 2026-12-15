use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::model::{CmdResult, GapAnswer, Snapshot};
use crate::shell::{apply, clock_now};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartFocusArgs {
    pub task_id: Option<String>,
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
pub struct ExtraFocusArgs {
    pub gap_id: String,
    pub minutes: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolveGapArgs {
    pub answer: GapAnswer,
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

#[tauri::command]
pub fn get_snapshot(app: AppHandle) -> CmdResult<Snapshot> {
    apply(&app, |_, _| Ok(Vec::new()))
}

#[tauri::command]
pub fn start_focus(app: AppHandle, args: StartFocusArgs) -> CmdResult<Snapshot> {
    apply(&app, |e, now| e.start_focus(now, args.task_id))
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
        resolve_gap,
        task_create,
        task_set_done,
        request_quit,
        confirm_quit,
        hide_window,
        auth_state,
        auth_start,
        auth_cancel,
        auth_sign_out,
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
        resolve_gap,
        task_create,
        task_set_done,
        request_quit,
        confirm_quit,
        hide_window,
        auth_state,
        auth_start,
        auth_cancel,
        auth_sign_out
    ]);
    builder
}
