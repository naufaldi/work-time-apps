//! What updates say.

use work_time_update::installed::Edition;
use work_time_update::{Problem, Version};

use super::live::{Stage, View};

pub const CHIP: &str = "Update";
pub const LATER: &str = "Later";
pub const DOWNLOAD: &str = "Download update";
pub const CANCEL: &str = "Cancel";
pub const RESTART: &str = "Restart to update";
pub const TRY_AGAIN: &str = "Try again";
pub const PAGE: &str = "Open release page";
pub const WHATS_NEW: &str = "What's new";
pub const BUSY: &str = "Finish your session first. The update waits until you're done.";

const REPAIR: &str = "Work Time needs a repair";
const STAND_IN: &str = "The setup didn't finish and the installed Work Time can't open. This is a temporary copy with your to-dos and history. To repair Work Time, download the setup from the release page, close this copy and run the setup.";

pub fn chip_name(view: &View) -> String {
    if view.edition == Edition::StandIn {
        return format!("Update: {REPAIR}");
    }
    match (&view.stage, view.stage.version()) {
        (Stage::Downloading { .. }, Some(v)) => format!("Update: downloading Work Time {v}"),
        (Stage::Ready(_), Some(v)) => format!("Update: Work Time {v} is ready to install"),
        (Stage::Failed { .. }, Some(v)) => format!("Update: Work Time {v} wasn't installed"),
        (_, Some(v)) => format!("Update: Work Time {v} is available"),
        _ => CHIP.into(),
    }
}

pub fn title(view: &View) -> String {
    if view.edition == Edition::StandIn {
        return REPAIR.into();
    }
    match (&view.stage, view.stage.version()) {
        (Stage::Downloading { .. }, Some(v)) => format!("Downloading {v}"),
        (Stage::Ready(_), Some(v)) => format!("Work Time {v} is ready"),
        (Stage::Failed { .. }, Some(v)) => format!("Work Time {v} wasn't installed"),
        (_, Some(v)) => format!("Work Time {v} is available"),
        (Stage::Checking, None) => "Checking for updates…".into(),
        (Stage::Unchecked, None) => "Couldn't check for updates".into(),
        _ => "Work Time is up to date".into(),
    }
}

pub fn body(view: &View) -> String {
    if view.edition == Edition::StandIn {
        return STAND_IN.into();
    }
    let Edition::Installed { version: have, .. } = &view.edition else {
        return String::new();
    };
    match &view.stage {
        Stage::Offered(_) if !view.installs => format!(
            "You have {have}. This version can't install updates by itself yet. Get the setup from the release page."
        ),
        Stage::Offered(release) if !view.can_install(release) => format!(
            "You have {have}. This version has to be installed by hand. Get the setup from the release page."
        ),
        Stage::Offered(_) => {
            format!("You have {have}. Your to-dos, history and settings stay as they are.")
        }
        Stage::Downloading { release, done } => progress(*done, release.size),
        Stage::Ready(_) => "Work Time closes, updates and opens again.".into(),
        Stage::Failed { problem, .. } => format!("{} You still have {have}.", why(*problem)),
        Stage::Unchecked => format!("Check your connection, then try again. You have {have}."),
        Stage::Quiet | Stage::Checking | Stage::Newest => format!("You have {have}."),
    }
}

pub fn progress(done: u64, size: u64) -> String {
    let mb = |n: u64| n as f64 / 1_000_000.0;
    format!("{:.1} of {:.1} MB", mb(done), mb(size))
}

fn why(problem: Problem) -> &'static str {
    match problem {
        Problem::Offline => "The download couldn't start. Check your connection, then try again.",
        Problem::Incomplete | Problem::Cancelled => "The download stopped early.",
        Problem::Untrusted => {
            "The download couldn't be verified as Work Time's, so it was deleted."
        }
        Problem::Unconfirmed => {
            "Windows couldn't confirm the download's signature. Check your connection, then try again."
        }
        Problem::Storage => "The update couldn't be saved. Check your free disk space.",
        Problem::StillOpen => "Work Time was still open when the update was due.",
        Problem::Setup => "The setup didn't finish.",
    }
}

/// The Account panel's version line and what its link says, if it has one.
pub fn about(view: &View) -> Option<(String, Option<String>)> {
    let have = match &view.edition {
        Edition::Installed { version, .. } => version,
        Edition::Portable => {
            return Some((
                "This portable copy doesn't update itself.".into(),
                Some("Open downloads".into()),
            ));
        }
        Edition::StandIn => {
            return Some((
                "This is a temporary copy.".into(),
                Some("See what happened".into()),
            ));
        }
        Edition::Elsewhere => return None,
    };
    let see = |v: &Version| Some(format!("See update {v}"));
    Some(match &view.stage {
        Stage::Checking => (format!("Version {have}. Checking…"), None),
        Stage::Newest => (format!("Version {have} is the newest."), None),
        Stage::Unchecked => (
            format!("Version {have}. Couldn't check for updates."),
            Some(TRY_AGAIN.into()),
        ),
        Stage::Quiet => (format!("Version {have}"), Some("Check for updates".into())),
        stage => (format!("Version {have}"), stage.version().and_then(see)),
    })
}
