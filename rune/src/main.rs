//! Work Time, native desktop. `cargo run` opens the window; `-- --snap out.png --scene history`
//! renders a surface headless; `-- --licenses` prints the bundled fonts' licence; `-- --claude-statusline`
//! is Claude Code's status line command; `-- --apply-update` is an update swapping the closed app.

#![deny(unsafe_code)]
#![cfg_attr(
    all(windows, not(debug_assertions), not(test)),
    windows_subsystem = "windows"
)]

#[cfg(all(windows, not(debug_assertions), not(test)))]
mod windows_stdio;

fn main() {
    #[cfg(all(windows, not(debug_assertions), not(test)))]
    windows_stdio::bind_missing_handles_to_nul();
    if std::env::args().nth(1).as_deref() == Some("--licenses") {
        print!("{}", wt_ui::typography::FONT_LICENSE);
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--claude-statusline") {
        work_time_rune::limits::claude_statusline();
        return;
    }
    if work_time_rune::updates::apply_if_asked() {
        return;
    }
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    work_time_rune::launch::launch();
}
