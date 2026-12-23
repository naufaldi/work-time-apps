//! The operating system's side: its notification permission for Work Time, posting, and its
//! settings page, through Rune's `rune-notify` (UNUserNotificationCenter on macOS, toasts under
//! the app's AppUserModelID on Windows, `org.freedesktop.Notifications` or the XDG portal on
//! Linux). The state shown is only what the system answered; nothing here assumes access.

use std::sync::mpsc;
use std::time::Duration;

use rune_notify::{Identity, Notification, Permission, PermissionOptions};
use work_time_core::notify::{AlertMessage, OsPermission, PLATFORM};

/// How long a status read waits for the system before saying it didn't answer.
const READ_WAIT: Duration = Duration::from_secs(5);
/// How long the macOS prompt may wait for the person.
const ASK_WAIT: Duration = Duration::from_secs(120);

/// What Work Time asks of the operating system. Calls may block; run them off the UI thread.
pub trait Os: Send + Sync + 'static {
    /// The system's permission now, or after its prompt when `ask` (macOS, not yet asked).
    /// `None` when the system didn't answer in time.
    fn permission(&self, ask: bool) -> Option<Permission>;
    /// Posts one notification under `id`; true when the system took it.
    fn post(&self, id: &str, message: &AlertMessage) -> bool;
    fn open_settings(&self) -> Result<(), String>;
    /// True while the system takes alerts but shows no banner and plays no sound for them.
    fn do_not_disturb(&self) -> bool {
        false
    }
}

/// The real operating system, through `rune-notify`.
#[derive(Clone, Copy, Debug, Default)]
pub struct RuneOs;

/// Gives this process Work Time's notification identity. Call it in `main` right after
/// `wt_shell::identity::claim()`, before any window. Windows registers the AppUserModelID
/// (`dev.naufaldi.worktime`, the app identifier) with its name under HKCU so toasts post as
/// Work Time; Linux names the sender and its desktop entry; macOS reads both from the bundle.
/// Headless runs register nothing.
pub fn register_identity() -> Result<(), String> {
    if rune::is_headless() {
        return Ok(());
    }
    rune_notify::register(&Identity::new(
        wt_shell::identity::APP_ID,
        wt_shell::identity::TITLE,
    ))
}

fn wait_for(
    start: impl FnOnce(Box<dyn FnOnce(Permission) + Send>),
    wait: Duration,
) -> Option<Permission> {
    let (tx, rx) = mpsc::channel();
    start(Box::new(move |p| {
        let _ = tx.send(p);
    }));
    rx.recv_timeout(wait).ok()
}

impl Os for RuneOs {
    fn permission(&self, ask: bool) -> Option<Permission> {
        if ask {
            wait_for(
                |cb| {
                    rune_notify::request_permission_with_options(
                        PermissionOptions::new().sound(true),
                        cb,
                    )
                },
                ASK_WAIT,
            )
        } else {
            wait_for(rune_notify::permission, READ_WAIT)
        }
    }

    fn post(&self, id: &str, message: &AlertMessage) -> bool {
        let n = Notification::new(id, message.title)
            .body(message.body.clone())
            .sound(!message.silent);
        confirmed_post(
            PLATFORM,
            || self.permission(false),
            || {
                rune_notify::request_permission_with_options(
                    PermissionOptions::new().sound(true),
                    |_| {},
                )
            },
            || rune_notify::post(&n),
            || shown_on_server(id),
        )
    }

    fn open_settings(&self) -> Result<(), String> {
        rune_notify::open_settings().map_err(|e| e.to_string())
    }

    fn do_not_disturb(&self) -> bool {
        work_time_foreground::do_not_disturb().unwrap_or(false)
    }
}

/// Linux: whether the notification server took the post. `rune_notify::post` only queues it;
/// the worker handles commands in order, so the delivered list read after it holds `id` only
/// when the server's `Notify` call succeeded.
fn shown_on_server(id: &str) -> bool {
    let (tx, rx) = mpsc::channel();
    rune_notify::delivered(move |list| {
        let _ = tx.send(list);
    });
    rx.recv_timeout(READ_WAIT)
        .is_ok_and(|list| list.iter().any(|n| n.id == id))
}

/// Posts one notification and says "sent" only once the system has taken it.
///
/// - macOS: only while access is allowed. Not asked yet shows the prompt without waiting on
///   it (the timer never blocks on a person) and reports this alert as not sent: a post made
///   before the answer is dropped on a denial after being called sent.
/// - Linux: waits for the background connection's first answer, so a launch alert isn't
///   refused only for coming first, then confirms the server took the post.
/// - Windows: `rune_notify::post` already checks the toast setting and reports a refused toast.
pub(super) fn confirmed_post(
    platform: &str,
    permission: impl Fn() -> Option<Permission>,
    ask: impl FnOnce(),
    post: impl FnOnce() -> bool,
    confirm: impl FnOnce() -> bool,
) -> bool {
    match platform {
        "macos" => match permission() {
            Some(Permission::Allowed | Permission::Provisional) => post(),
            Some(Permission::NotDetermined) => {
                ask();
                false
            }
            _ => false,
        },
        "windows" => post(),
        _ => {
            if !matches!(
                permission(),
                Some(Permission::Allowed | Permission::Provisional)
            ) {
                return false;
            }
            post() && confirm()
        }
    }
}

/// The state and its reason, in words a person can act on, for `platform`
/// (`work_time_core::notify::PLATFORM`: `macos`, `windows` or `other`).
pub fn read_status(platform: &str, answer: Option<Permission>) -> (OsPermission, Option<String>) {
    let said = |s: &str| Some(s.to_string());
    match (platform, answer) {
        (_, Some(Permission::Allowed | Permission::Provisional)) => (OsPermission::Granted, None),
        ("macos", Some(Permission::NotDetermined)) => (OsPermission::NotDetermined, None),
        ("macos", Some(Permission::Denied)) => (
            OsPermission::Denied,
            said("Notifications for Work Time are off in System Settings."),
        ),
        ("macos", Some(_)) => (
            OsPermission::Unknown,
            said(
                "This development build has no app identity, so macOS can't report or ask for notification access. Install Work Time to check it.",
            ),
        ),
        ("macos", None) => (
            OsPermission::Unknown,
            said("macOS didn't answer. Try again in a moment."),
        ),
        ("windows", Some(Permission::Denied)) => (
            OsPermission::Denied,
            said("Windows turned notifications off for Work Time."),
        ),
        ("windows", Some(_)) => (
            OsPermission::Unknown,
            said("Windows couldn't report the notification setting for this build."),
        ),
        ("windows", None) => (
            OsPermission::Unknown,
            said("Windows didn't answer. Try again in a moment."),
        ),
        (_, Some(Permission::Denied)) => (
            OsPermission::Denied,
            said("This system's notification service refused Work Time."),
        ),
        (_, Some(_)) => (
            OsPermission::Unknown,
            said(
                "No notification service is running on this system, so desktop alerts can't show.",
            ),
        ),
        (_, None) => (
            OsPermission::Unknown,
            said("This system's notification service didn't answer. Try again in a moment."),
        ),
    }
}
