//! Browser preview bridge: serves the real timer engine over HTTP for the UI-only preview.
//! Desktop-only features (tray, notifications, keychain, Clerk sign-in) are not available here.
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use work_time_lib::commands::{
    ExtraFocusArgs, HistoryArgs, LinkSessionArgs, ResolveGapArgs, SceneryArgs, SessionCategoryArgs,
    StartFocusArgs, TaskCreateArgs, TaskDeleteArgs, TaskDoneArgs, TaskIdsArgs, TaskRenameArgs,
    WaterDrinkArgs, WaterHoursArgs, WaterLogArgs, WaterServingsArgs, WaterSettingsArgs,
    WaterTargetArgs, WaterUndoArgs,
};
use work_time_lib::engine::Engine;
use work_time_lib::model::{CmdResult, CommandError};

struct State {
    engine: Engine,
    offset_ms: i64,
}

fn wall() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn args<T: serde::de::DeserializeOwned>(body: &Value) -> CmdResult<T> {
    serde_json::from_value(body.get("args").cloned().unwrap_or(Value::Null))
        .map_err(|e| CommandError::Invalid(e.to_string()))
}

fn handle(st: &mut State, cmd: &str, body: &Value) -> CmdResult<Value> {
    let now = wall() + st.offset_ms;
    let e = &mut st.engine;
    match cmd {
        "get_snapshot" => {}
        "start_focus" => {
            let a: StartFocusArgs = args(body)?;
            e.start_focus_in(now, a.task_id, a.category)?;
        }
        "pause" => {
            e.pause(now)?;
        }
        "resume" => {
            e.resume(now)?;
        }
        "finish" => {
            e.finish(now)?;
        }
        "start_break" => {
            e.start_break(now)?;
        }
        "set_extra_focus" => {
            let a: ExtraFocusArgs = args(body)?;
            e.set_extra_focus(&a.gap_id, a.minutes)?;
        }
        "link_session" => {
            let a: LinkSessionArgs = args(body)?;
            e.link_session(&a.session_id, a.task_id.as_deref())?;
        }
        "set_session_category" => {
            let a: SessionCategoryArgs = args(body)?;
            e.set_session_category(&a.session_id, &a.category)?;
        }
        "resolve_gap" => {
            let a: ResolveGapArgs = args(body)?;
            e.resolve_gap(now, a.answer)?;
        }
        "task_create" => {
            let a: TaskCreateArgs = args(body)?;
            e.task_create(now, &a.title, a.estimate)?;
        }
        "task_set_done" => {
            let a: TaskDoneArgs = args(body)?;
            e.task_set_done(now, &a.task_id, a.done)?;
        }
        "task_rename" => {
            let a: TaskRenameArgs = args(body)?;
            e.task_rename(&a.task_id, &a.title)?;
        }
        "task_delete" => {
            let a: TaskDeleteArgs = args(body)?;
            e.task_delete(&a.task_id)?;
        }
        "tasks_archive" => {
            let a: TaskIdsArgs = args(body)?;
            e.tasks_archive(now, &a.task_ids)?;
        }
        "tasks_restore" => {
            let a: TaskIdsArgs = args(body)?;
            e.tasks_restore(&a.task_ids)?;
        }
        "history_query" => {
            let a: HistoryArgs = args(body)?;
            return Ok(serde_json::to_value(e.history(&a.day, now)?)?);
        }
        "water_log" => {
            let a: WaterLogArgs = args(body)?;
            e.water_drink(now, a.kind, a.nudge_id.as_deref(), &a.drink())?;
        }
        "water_settings" => {
            let a: WaterSettingsArgs = args(body)?;
            e.water_settings(now, a.into())?;
        }
        "water_remove" => {
            let a: WaterDrinkArgs = args(body)?;
            e.water_remove(now, &a.drink_id)?;
        }
        "water_restore" => {
            let a: WaterDrinkArgs = args(body)?;
            e.water_restore(now, &a.drink_id)?;
        }
        "water_servings" => {
            let a: WaterServingsArgs = args(body)?;
            e.water_servings(a.servings, &a.default_id)?;
        }
        "water_target" => {
            let a: WaterTargetArgs = args(body)?;
            e.water_target(a.drinks, a.ml)?;
        }
        "water_hours" => {
            let a: WaterHoursArgs = args(body)?;
            e.water_hours(a.window()?)?;
        }
        "water_undo" => {
            let a: WaterUndoArgs = args(body)?;
            e.water_undo(now, &a.drink_id)?;
        }
        "set_scenery" => {
            let a: SceneryArgs = args(body)?;
            e.set_scenery(&a.scenery)?;
        }
        "preview_advance" => {
            let ms = body
                .get("ms")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(0, 30 * 60_000);
            let mut left = ms;
            while left > 0 {
                let step = left.min(15_000);
                st.offset_ms += step;
                left -= step;
                st.engine.tick(wall() + st.offset_ms)?;
            }
            return Ok(serde_json::to_value(
                st.engine.snapshot(wall() + st.offset_ms)?,
            )?);
        }
        "auth_state" | "auth_start" | "auth_cancel" | "auth_sign_out" => {
            return Ok(json!({
                "status": "preview",
                "mode": null,
                "account": null,
                "message": "This is the browser preview. Sign in and Register open Clerk in your system browser from the desktop app only."
            }));
        }
        "sync_state" | "sync_now" | "sync_merge_local" => {
            return Ok(json!({
                "state": "preview",
                "pending": 0,
                "lastSyncedAt": null,
                "message": null,
                "mergeOffer": null
            }));
        }
        _ => {
            return Err(CommandError::NotAllowed(format!(
                "{cmd} isn't available in the browser preview"
            )))
        }
    }
    Ok(serde_json::to_value(e.snapshot(now)?)?)
}

fn main() {
    let port: u16 = std::env::var("WORK_TIME_PREVIEW_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(1421);
    // Disposable data only: a throwaway database, never the desktop app's profiles, session or keychain.
    let db = std::env::var("WORK_TIME_PREVIEW_DB").unwrap_or_else(|_| {
        std::env::temp_dir()
            .join("work-time-preview.db")
            .to_string_lossy()
            .into_owned()
    });
    let engine = Engine::open(std::path::Path::new(&db), wall()).expect("open preview database");
    let state = Arc::new(Mutex::new(State {
        engine,
        offset_ms: 0,
    }));
    {
        let state = state.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            if let Ok(mut s) = state.lock() {
                let now = wall() + s.offset_ms;
                let _ = s.engine.tick(now);
            }
        });
    }
    let server = tiny_http::Server::http(("127.0.0.1", port)).expect("bind preview port");
    eprintln!("work-time preview bridge on http://127.0.0.1:{port}");
    for mut req in server.incoming_requests() {
        let cmd = req
            .url()
            .trim_start_matches("/api/")
            .split('?')
            .next()
            .unwrap_or("")
            .to_string();
        let mut raw = String::new();
        let _ = req.as_reader().read_to_string(&mut raw);
        let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
        let result = match state.lock() {
            Ok(mut s) => handle(&mut s, &cmd, &body),
            Err(_) => Err(CommandError::Storage("preview engine unavailable".into())),
        };
        let (code, out) = match result {
            Ok(v) => (200, v),
            Err(e) => (400, serde_json::to_value(&e).unwrap_or(Value::Null)),
        };
        let header = tiny_http::Header::from_bytes("Content-Type", "application/json")
            .expect("static header");
        let _ = req.respond(
            tiny_http::Response::from_string(out.to_string())
                .with_status_code(code)
                .with_header(header),
        );
    }
}
