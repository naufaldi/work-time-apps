use std::path::Path;

fn release_version() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("windows-version.txt");
    println!("cargo:rerun-if-changed=target/windows-version.txt");
    std::fs::read_to_string(&path)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let icon = "../packaging/rune/icons/icon.ico";
        let version = release_version();
        println!("cargo:rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            .set_icon_with_id(icon, "1")
            .set("ProductName", "Work Time")
            .set("FileDescription", "Work Time")
            .set("ProductVersion", version.as_str())
            .set("FileVersion", version.as_str())
            .set("OriginalFilename", "work-time.exe")
            .compile_for("work-time")
            .expect("embed Work Time's Windows icon and version metadata");
    }
}
