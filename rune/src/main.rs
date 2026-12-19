//! Work Time, native desktop. `cargo run` opens the window; `-- --snap out.png --scene history`
//! renders a surface headless; `-- --licenses` prints the bundled fonts' licence.

#![forbid(unsafe_code)]

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--licenses") {
        print!("{}", wt_ui::typography::FONT_LICENSE);
        return;
    }
    #[cfg(windows)]
    rune::set_app_icon_resource(1);
    work_time_rune::launch::launch();
}
