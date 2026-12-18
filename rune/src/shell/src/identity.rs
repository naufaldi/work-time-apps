//! Who the app is to the operating system, and the one-running-copy rule.

/// Reverse-DNS app id the OS uses; it stays `dev.naufaldi.worktime` so existing data folders and
/// credentials keep working.
pub const APP_ID: &str = "dev.naufaldi.worktime";
pub const TITLE: &str = "Work Time";

/// Names the app to the OS and makes this process its only running copy. Call first in
/// `main`, before any window. Returns false when another copy already runs: that copy has been
/// asked to show its main window, so return from `main` without opening anything.
/// Headless runs (`--snap` and tests) skip the claim and always return true.
pub fn claim() -> bool {
    rune::set_app_id(APP_ID);
    rune::taskbar::set_linux_desktop_id(APP_ID);
    if rune::is_headless() {
        return true;
    }
    rune::single_instance(APP_ID)
}
