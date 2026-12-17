const COMMANDS: &[&str] = &[
    "get_snapshot",
    "start_focus",
    "pause",
    "resume",
    "finish",
    "start_break",
    "set_extra_focus",
    "link_session",
    "set_session_category",
    "resolve_gap",
    "task_create",
    "task_set_done",
    "task_rename",
    "task_delete",
    "tasks_archive",
    "tasks_restore",
    "history_query",
    "water_log",
    "water_settings",
    "water_undo",
    "water_remove",
    "water_restore",
    "water_servings",
    "water_target",
    "water_hours",
    "set_scenery",
    "request_quit",
    "confirm_quit",
    "hide_window",
    "auth_state",
    "auth_start",
    "auth_cancel",
    "auth_sign_out",
    "calendar_state",
    "calendar_connect",
    "calendar_cancel",
    "calendar_disconnect",
    "calendar_refresh",
    "sync_state",
    "sync_now",
    "sync_merge_local",
    "mini_open",
    "mini_primary",
    "mini_show_main",
    "mini_state",
    "mini_set_on_top",
    "export_data",
    "account_delete",
    "notifications_state",
    "notifications_set",
    "notifications_request",
    "notifications_open_settings",
    "notifications_test",
];

fn main() {
    let mut commands = COMMANDS.to_vec();
    if std::env::var_os("CARGO_FEATURE_E2E_CLOCK").is_some() {
        commands.push("e2e_advance_clock");
    }
    let commands: &'static [&'static str] = Box::leak(commands.into_boxed_slice());
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(commands)),
    )
    .expect("failed to run tauri-build");
}
