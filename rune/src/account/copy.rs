//! The Account panel's words.

use super::auth::{AuthStatus, AuthView};
use super::sync::store::LocalData;
use super::sync::{SyncStatus, SyncView};

/// How a status dot reads: on, waiting, needing attention, or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    On,
    Wait,
    Warn,
    Off,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub text: String,
    pub tone: Tone,
}

fn label(text: impl Into<String>, tone: Tone) -> Label {
    Label {
        text: text.into(),
        tone,
    }
}

/// The quiet sync state shown with the account: Synced · Syncing · Offline, N pending ·
/// Needs sign-in.
pub fn sync_label(sync: &SyncView) -> Option<Label> {
    let pending = if sync.pending > 0 {
        format!(" · {} pending", sync.pending)
    } else {
        String::new()
    };
    Some(match sync.state {
        SyncStatus::Synced if sync.pending > 0 => label(format!("Syncing{pending}"), Tone::Wait),
        SyncStatus::Synced => label("Synced", Tone::On),
        SyncStatus::Syncing if sync.pending > 0 => label(format!("Syncing{pending}"), Tone::Wait),
        SyncStatus::Syncing => label("Syncing…", Tone::Wait),
        SyncStatus::Offline => label(format!("Offline{pending}"), Tone::Warn),
        SyncStatus::NeedsSignIn => label("Needs sign-in", Tone::Warn),
        SyncStatus::Error => label(format!("Sync paused{pending}"), Tone::Warn),
        SyncStatus::Unconfigured => label("Sync isn't set up", Tone::Off),
        SyncStatus::Deleted => label("Account deleted", Tone::Warn),
        SyncStatus::Off => return None,
    })
}

/// How long ago the service last answered, or that it hasn't yet. `None` where sync is off.
pub fn last_synced(sync: &SyncView, now: i64) -> Option<String> {
    if !tries_by_itself(sync) {
        return None;
    }
    let Some(at) = sync.last_synced_at else {
        return Some("No sync confirmed yet".into());
    };
    let min = (now - at).max(0) / 60_000;
    let ago = |n: i64, unit: &str| format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" });
    let age = match min {
        0 => "just now".into(),
        1..60 => format!("{min} min ago"),
        60..1440 => ago(min / 60, "hour"),
        _ => ago(min / 1440, "day"),
    };
    Some(format!("Last synced {age}"))
}

/// When sync runs without Sync now: `sync::PULL_EVERY_MS`, or its backoff after a failure.
pub fn sync_schedule(sync: &SyncView) -> Option<&'static str> {
    tries_by_itself(sync).then_some(match sync.state {
        SyncStatus::Offline | SyncStatus::Error => "Retries by itself within about 5 min",
        _ => "Syncs about every 30 sec while open",
    })
}

fn tries_by_itself(sync: &SyncView) -> bool {
    matches!(
        sync.state,
        SyncStatus::Synced | SyncStatus::Syncing | SyncStatus::Offline | SyncStatus::Error
    )
}

/// The chip in the bar.
pub fn chip(auth: &AuthView, sync: &SyncView) -> Label {
    match auth.status {
        AuthStatus::SignedIn => {
            let tone = match sync_label(sync).map(|l| l.tone) {
                Some(t @ (Tone::Warn | Tone::Wait)) => t,
                _ => Tone::On,
            };
            let text = auth
                .account
                .as_ref()
                .and_then(|a| a.email.clone().or_else(|| a.name.clone()))
                .unwrap_or_else(|| "Signed in".into());
            label(text, tone)
        }
        AuthStatus::Pending => label("Waiting for browser…", Tone::Wait),
        AuthStatus::NeedsSignIn => label("Needs sign-in", Tone::Warn),
        AuthStatus::SignedOut | AuthStatus::Unconfigured => label("Sign in", Tone::Off),
    }
}

/// Who the panel talks about: the account's email, else its name.
pub fn who(auth: &AuthView) -> String {
    auth.account
        .as_ref()
        .and_then(|a| a.email.clone().or_else(|| a.name.clone()))
        .unwrap_or_else(|| "your account".into())
}

/// P18: the account can't change during a focus, a break or an open keep/discard question.
/// `phase` is the snapshot's phase name; the words are `work_time_core::profile`'s.
pub fn switch_blocker(phase: &str) -> Option<&'static str> {
    match phase {
        "focus" => Some("Finish or stop the focus first, then switch accounts."),
        "break" => Some("Wait for the break to end, then switch accounts."),
        "gapPending" => Some("Answer the keep or discard question first."),
        _ => None,
    }
}

pub fn changes(n: i64) -> String {
    if n == 1 {
        "1 change".into()
    } else {
        format!("{n} changes")
    }
}

pub fn merge_summary(offer: &LocalData) -> String {
    let mut parts: Vec<String> = Vec::new();
    let count = |n: i64, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    if offer.tasks > 0 {
        parts.push(count(offer.tasks, "to-do", "to-dos"));
    }
    if offer.sessions > 0 {
        parts.push(count(offer.sessions, "finished focus", "finished focuses"));
    }
    if offer.drinks > 0 {
        parts.push(count(offer.drinks, "water log", "water logs"));
    }
    match parts.len() {
        0..=2 => parts.join(" and "),
        n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
    }
}

/// What deleting this computer's copy costs, from a freshly read sync state.
pub fn delete_warning(sync: &SyncView, who: &str) -> String {
    match sync.state {
        SyncStatus::Off | SyncStatus::Unconfigured => format!(
            "Sync isn't set up, so this is the only copy of {who}'s to-dos and focus history. Deleting removes it from this computer and signs you out."
        ),
        SyncStatus::Deleted => format!(
            "{who}'s account was deleted, so nothing here can sync. Deleting removes this computer's copy and signs you out. Export JSON first if you want to keep it."
        ),
        _ if sync.pending > 0 => format!(
            "{} from this computer {} synced yet and will be lost. Everything already synced stays in {who}'s account.",
            changes(sync.pending),
            if sync.pending == 1 {
                "hasn't"
            } else {
                "haven't"
            }
        ),
        _ => format!(
            "Everything here is synced to {who}'s account and comes back when you sign in. Deleting removes this computer's copy and signs you out."
        ),
    }
}

/// What deleting the whole account removes, from a freshly read sync state.
pub fn account_delete_warning(pending: Option<i64>, who: &str) -> String {
    let base = format!(
        "Deletes {who}'s to-dos, focus history, breaks and water logs from Work Time's sync service and this computer, then signs you out. Other computers stop syncing. This can't be undone; your Clerk sign-in stays."
    );
    match pending {
        None | Some(0) => base,
        Some(p) => format!(
            "{base} {} on this computer {} synced and will be lost. Export JSON first to keep a copy.",
            changes(p),
            if p == 1 { "hasn't" } else { "haven't" }
        ),
    }
}

/// Signing out while changes wait to upload.
pub fn leave_warning(pending: i64, who: &str) -> String {
    let one = pending == 1;
    format!(
        "{} not yet synced. {} on this computer and {} the next time you sign in as {who}.",
        changes(pending),
        if one { "It stays" } else { "They stay" },
        if one { "uploads" } else { "upload" }
    )
}

/// Signing out of a deleted account with work that never synced.
pub fn leave_deleted_warning(pending: i64) -> String {
    format!(
        "{} here never synced and won't: this account was deleted. They stay on this computer, apart from other accounts, until you delete this computer's copy.",
        changes(pending)
    )
}

pub fn merge_prompt(offer: &LocalData, who: &str) -> String {
    let one = offer.tasks + offer.sessions + offer.drinks == 1;
    format!(
        "This computer has {} from before you signed in. Move {} into {who}? Moved work syncs to your other computers.",
        merge_summary(offer),
        if one { "it" } else { "them" }
    )
}

pub fn signed_in_note(who: &str) -> String {
    format!(
        "Signed in as {who}. To-dos, finished focus and breaks with their categories, to-do links and extra focus, and water logs sync between your computers; a running timer and water reminders stay on the computer they run on. Signing out keeps this account's copy here, apart from other accounts."
    )
}

pub fn ended_note(who: &str) -> String {
    format!("Your sign-in for {who} ended. Your work on this computer is still here.")
}

pub const SIGNED_OUT_NOTE: &str =
    "Optional. Without an account, everything stays on this computer.";
pub const PANEL_DESCRIPTION: &str =
    "Clerk's sign-in page opens in your browser. Work Time never asks for your password.";
pub const DATA_NOTE: &str = "JSON keeps everything: to-dos, focus history with its categories, to-do links and extra focus, breaks and water logs. CSV is the History ledger for spreadsheets. No sign-in details are included.";

pub fn pending_note(register: bool) -> String {
    format!(
        "{} in the browser window that just opened. The timer keeps running here.",
        if register {
            "Create your account"
        } else {
            "Sign in"
        }
    )
}
