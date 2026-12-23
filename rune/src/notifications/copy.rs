//! The bell's words. The panel never claims delivery the operating system hasn't allowed.

use work_time_core::notify::{NotifyView, OsPermission};

pub const TITLE: &str = "Notifications";
pub const DESCRIPTION: &str =
    "Desktop alerts with sound, even with the window closed. Saved on this computer.";
pub const SWITCH: &str = "Desktop notifications";
pub const TRIGGER: &str = "Notifications";
pub const TRIGGER_BLOCKED: &str = "Notifications: blocked";
pub const LIST_LABEL: &str = "What Work Time sends";
pub const TEST_SENT: &str = "Test sent. If nothing appeared, check notification settings.";
pub const TEST_SENT_QUIETLY: &str =
    "Test sent. With Do not disturb on, look for it in Windows' notification center.";
pub const TEST_NEEDS_ON: &str = "Turn notifications on first.";

/// What Work Time sends.
pub const SENT: [&str; 4] = [
    "Focus starts, and focus ends with the break due",
    "A quiet reminder 5 minutes after focus ends",
    "Break starts and break ends",
    "Water reminders, as set in Water",
];

/// Windows doesn't say whether the person made Work Time a priority app, so the words allow for it.
const DO_NOT_DISTURB: &str = "Do not disturb is on in Windows. Alerts show no banner and make no sound unless Work Time is a priority app.";

const FALLBACK: &str = "The tray badge, the dial and the cards in the app still show each moment.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Alerts reach the system.
    Ok,
    /// Something blocks them.
    Warn,
    Quiet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Request,
    Settings,
    Test,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Request => "Allow notifications",
            Action::Settings => "Open notification settings",
            Action::Test => "Send a test",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Action::Request => "notify/request",
            Action::Settings => "notify/settings",
            Action::Test => "notify/test",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub tone: Tone,
    pub line: String,
    pub actions: Vec<Action>,
}

fn os_name(v: &NotifyView) -> &'static str {
    match v.platform {
        "macos" => "macOS",
        "windows" => "Windows",
        _ => "This system",
    }
}

/// What the panel says and offers for one state.
pub fn status(v: &NotifyView) -> Status {
    if !v.enabled {
        return Status {
            tone: Tone::Quiet,
            line: format!("Off. {FALLBACK}"),
            actions: Vec::new(),
        };
    }
    match v.permission {
        OsPermission::Granted if v.do_not_disturb => Status {
            tone: Tone::Quiet,
            line: DO_NOT_DISTURB.into(),
            actions: vec![Action::Settings, Action::Test],
        },
        OsPermission::Granted => Status {
            tone: Tone::Ok,
            line: format!("{} allows Work Time's notifications.", os_name(v)),
            actions: vec![Action::Test],
        },
        OsPermission::NotDetermined => Status {
            tone: Tone::Warn,
            line: format!(
                "{} hasn't been asked yet. Allow notifications to see them.",
                os_name(v)
            ),
            actions: if v.can_request {
                vec![Action::Request]
            } else {
                Vec::new()
            },
        },
        OsPermission::Denied => Status {
            tone: Tone::Warn,
            line: format!(
                "{} {FALLBACK}",
                v.detail.clone().unwrap_or_else(|| format!(
                    "{} is blocking Work Time's notifications.",
                    os_name(v)
                ))
            ),
            actions: if v.can_open_settings {
                vec![Action::Settings]
            } else {
                Vec::new()
            },
        },
        OsPermission::Unknown => Status {
            tone: Tone::Quiet,
            line: v.detail.clone().unwrap_or_else(|| {
                format!(
                    "{} didn't say whether notifications are allowed.",
                    os_name(v)
                )
            }),
            actions: if v.can_open_settings {
                vec![Action::Test, Action::Settings]
            } else {
                vec![Action::Test]
            },
        },
    }
}
