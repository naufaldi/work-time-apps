use work_time_core::activity::Sample;

#[cfg(windows)]
mod quiet;
#[cfg(target_os = "linux")]
mod x11;

/// Whether Windows' Do not disturb is on, which hides banners and mutes notification sounds.
/// `None` when the system can't say (before Windows 11 22H2, and on macOS and Linux).
#[cfg(windows)]
pub fn do_not_disturb() -> Option<bool> {
    quiet::do_not_disturb().ok()
}

#[cfg(not(windows))]
pub fn do_not_disturb() -> Option<bool> {
    None
}

#[cfg(target_os = "linux")]
pub fn sample() -> Sample {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Sample::Unavailable;
    }
    x11::sample().unwrap_or(Sample::Unavailable)
}

#[cfg(any(target_os = "macos", windows))]
pub fn sample() -> Sample {
    unsafe extern "C" {
        fn foreground(name: *mut u8, capacity: u32, idle: *mut u32) -> i32;
    }
    let mut name = [0u8; 512];
    let mut idle = 0;
    // SAFETY: `foreground` is the platform's read-only query: `name` is a live writable buffer
    // of 512 bytes and `idle` is a live writable u32, both valid for the call's duration.
    match unsafe { foreground(name.as_mut_ptr(), name.len() as u32, &mut idle) } {
        1 => Sample::Locked,
        2 => Sample::Unknown,
        0 => match std::ffi::CStr::from_bytes_until_nul(&name)
            .ok()
            .and_then(|s| s.to_str().ok())
        {
            Some(app) => Sample::App(app.to_owned(), idle.into()),
            None => Sample::Unknown,
        },
        _ => Sample::Unavailable,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn sample() -> Sample {
    Sample::Unavailable
}
