const COMMANDS: &[&str] = &[
    "get_snapshot",
    "start_focus",
    "pause",
    "resume",
    "finish",
    "start_break",
    "set_extra_focus",
    "resolve_gap",
    "task_create",
    "task_set_done",
    "request_quit",
    "confirm_quit",
    "hide_window",
    "auth_state",
    "auth_start",
    "auth_cancel",
    "auth_sign_out",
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
