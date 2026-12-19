fn main() {
    let file = match std::env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "macos" => {
            println!("cargo:rustc-link-lib=framework=AppKit");
            println!("cargo:rustc-link-lib=framework=CoreGraphics");
            "src/mac.m"
        }
        "windows" => {
            println!("cargo:rustc-link-lib=user32");
            "src/windows.c"
        }
        _ => return,
    };
    println!("cargo:rerun-if-changed={file}");
    cc::Build::new().file(file).compile("foreground");
}
