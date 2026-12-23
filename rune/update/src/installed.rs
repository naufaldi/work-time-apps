//! Whether the running copy came from the per-user setup, and which version that installed.

use std::path::{Path, PathBuf};

use crate::Version;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edition {
    /// The per-user Windows setup put this copy here.
    Installed { version: Version, app: PathBuf },
    /// A Windows copy the setup knows nothing about. It never changes itself.
    Portable,
    /// The updates folder's copy, opened because the installed program couldn't be put back.
    StandIn,
    /// macOS and Linux, whose packages have no updater.
    Elsewhere,
}

/// `entry` is the setup's folder and version from the uninstall list. The running program must
/// be the one in that folder: a portable copy beside an installed one stays portable.
pub fn edition(program: &Path, entry: Option<(PathBuf, String)>) -> Edition {
    let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    match entry {
        Some((folder, version)) if same(program, &folder.join("work-time.exe")) => {
            match version.parse() {
                Ok(version) => Edition::Installed {
                    version,
                    app: folder.join("work-time.exe"),
                },
                Err(()) => Edition::Portable,
            }
        }
        _ => Edition::Portable,
    }
}

#[cfg(not(windows))]
pub fn running() -> Edition {
    Edition::Elsewhere
}

#[cfg(windows)]
pub fn running() -> Edition {
    match std::env::current_exe() {
        Ok(program) => edition(&program, entry()),
        Err(_) => Edition::Portable,
    }
}

/// The setup's per-user uninstall entry: `AppId` in `work-time-setup.iss` plus Inno's `_is1`.
#[cfg(windows)]
pub fn entry() -> Option<(PathBuf, String)> {
    Some((value("InstallLocation")?.into(), value("DisplayVersion")?))
}

#[cfg(not(windows))]
pub fn entry() -> Option<(PathBuf, String)> {
    None
}

#[cfg(windows)]
fn value(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};

    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let key =
        wide("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\dev.naufaldi.worktime_is1");
    let name = wide(name);
    let mut text = [0u16; 1024];
    let mut bytes = size_of_val(&text) as u32;
    // SAFETY: both names end in a zero and the buffer's size in bytes is passed.
    let failed = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let units = (bytes as usize / 2).checked_sub(1)?;
    (failed == 0)
        .then(|| String::from_utf16(&text[..units]).ok())
        .flatten()
}
