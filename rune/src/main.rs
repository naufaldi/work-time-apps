//! Work Time, native desktop. `cargo run` opens the window; `-- --snap out.png --scene history`
//! renders a surface headless; `-- --licenses` prints the bundled fonts' licence.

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
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    work_time_rune::launch::launch();
}
