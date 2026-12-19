fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let icon = "../packaging/rune/icons/icon.ico";
        println!("cargo:rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            .set_icon_with_id(icon, "1")
            .compile_for("work-time")
            .expect("embed Work Time's Windows icon");
    }
}
