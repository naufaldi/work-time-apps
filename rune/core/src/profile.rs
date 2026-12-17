//! Profiles (TRD §6.2, §6.4): the folder each account's database lives in, when the open
//! profile may be swapped, and the cleanup that removes an account's copy from this computer.
//! Sign-in itself (tokens, Clerk, the browser flow) belongs to the accounts adapter; what is
//! here is everything about where data lives and when it may be removed.

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::engine::Engine;
use crate::model::{Alert, CmdResult, CommandError, Phase};

/// Profile folder name for an account id; never trusts the id as a path.
pub fn profile_key(account_id: &str) -> String {
    let clean: String = account_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect();
    let digest = URL_SAFE_NO_PAD.encode(&Sha256::digest(account_id.as_bytes())[..6]);
    format!("acct-{clean}-{digest}")
}

pub fn local_profile(base: &Path) -> PathBuf {
    base.join("profiles").join("local")
}

pub fn account_profile(base: &Path, account_id: &str) -> PathBuf {
    base.join("profiles").join(profile_key(account_id))
}

/// The database file of a profile folder.
pub fn database(dir: &Path) -> PathBuf {
    dir.join("work-time.db")
}

fn saved_path(base: &Path) -> PathBuf {
    base.join("session.json")
}

/// Written before sign-out cleanup starts and removed when it is done, so a crash or a
/// failed delete is finished on the next launch.
fn cleanup_marker(base: &Path) -> PathBuf {
    base.join("signout-pending.json")
}

fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn remove_dir(path: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Removes an account's tokens from wherever the accounts adapter keeps them.
pub trait TokenStore {
    fn delete(&self, account_id: &str) -> Result<(), String>;
}

/// What the sign-out cleanup needs from the other adapters on this computer.
pub struct Cleanup<'a> {
    pub tokens: &'a dyn TokenStore,
    /// Removes an account's data held by another adapter (Calendar) from its profile folder.
    pub forget: &'a dyn Fn(&Path) -> Result<(), String>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    account: SavedAccount,
}

#[derive(Serialize, Deserialize)]
struct SavedAccount {
    id: String,
}

#[derive(Serialize, Deserialize)]
struct Marker {
    account_id: String,
    #[serde(default)]
    delete_data: bool,
}

/// US-130: removes an account's tokens, saved session and local database from this computer.
/// The marker stays until every step succeeds.
pub fn remove_account_data(
    base: &Path,
    cleanup: &Cleanup<'_>,
    account_id: &str,
) -> Result<(), String> {
    finish_sign_out(base, cleanup, account_id, true)
}

/// Signs an account out of this computer: its saved session and tokens are removed, and with
/// `delete_data` its profile database too. Without it, the profile stays in its own folder,
/// unreachable to any other account, until this account signs in again. The intent is recorded
/// first, so a failed step is finished at the next launch.
pub fn finish_sign_out(
    base: &Path,
    cleanup: &Cleanup<'_>,
    account_id: &str,
    delete_data: bool,
) -> Result<(), String> {
    record_sign_out_intent(base, account_id, delete_data)?;
    let saved: Option<Saved> = std::fs::read(saved_path(base))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let owned_by_account = match &saved {
        Some(s) => s.account.id == account_id,
        None => true,
    };
    if owned_by_account {
        remove_file(&saved_path(base))?;
    }
    cleanup.tokens.delete(account_id)?;
    (cleanup.forget)(&account_profile(base, account_id))?;
    if delete_data {
        remove_dir(&account_profile(base, account_id))?;
    }
    remove_file(&cleanup_marker(base))
}

/// Persists the decision to sign an account out. Once this succeeds the account's profile is
/// never opened again, even if later cleanup steps fail or the app crashes.
pub fn record_sign_out_intent(
    base: &Path,
    account_id: &str,
    delete_data: bool,
) -> Result<(), String> {
    let marker = serde_json::to_vec(&Marker {
        account_id: account_id.to_string(),
        delete_data,
    })
    .map_err(|e| e.to_string())?;
    write_atomic(&cleanup_marker(base), &marker)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Finishes an earlier sign-out whose cleanup didn't complete. Until it does, no new
/// sign-in may start, so the cleanup can never touch a later session's data.
/// Returns whether an unfinished sign-out was found and completed.
pub fn finish_unfinished_cleanup(base: &Path, cleanup: &Cleanup<'_>) -> Result<bool, String> {
    let bytes = match std::fs::read(cleanup_marker(base)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.to_string()),
    };
    let m: Marker = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    finish_sign_out(base, cleanup, &m.account_id, m.delete_data).map(|_| true)
}

/// P18: switching accounts only with no focus, break or keep/discard question open.
pub fn switch_blocker(phase: &Phase) -> Option<&'static str> {
    match phase {
        Phase::Idle | Phase::BreakOver { .. } | Phase::FocusOver { .. } => None,
        Phase::Focus { .. } => Some("Finish or stop the focus first, then switch accounts."),
        Phase::Break { .. } => Some("Wait for the break to end, then switch accounts."),
        Phase::GapPending { .. } => Some("Answer the keep or discard question first."),
    }
}

/// Opens a profile's database and runs its first reconcile, the way a launch does. Returns
/// the alerts that launch claimed so the caller delivers them exactly as it does a command's;
/// they can never be recovered from a later tick. A break that ended while the app was closed
/// is claimed as suppressed here and adds no alert.
pub fn open_profile(dir: &Path, now: i64) -> CmdResult<(Engine, Vec<Alert>)> {
    std::fs::create_dir_all(dir).map_err(|e| CommandError::Storage(e.to_string()))?;
    let mut engine = Engine::open(&database(dir), now)?;
    let alerts = engine.launch(now)?;
    Ok((engine, alerts))
}

/// Swaps the open database for another profile, closing an Outside-cycle gap first. Refuses
/// while a focus, break or keep/discard question is open, so nothing is left behind in the
/// profile being left. Returns the alerts claimed while closing the old profile and launching
/// the new one, for the caller to deliver.
pub fn switch_profile(current: &mut Engine, dir: &Path, now: i64) -> CmdResult<Vec<Alert>> {
    if let Some(msg) = switch_blocker(&current.phase()?) {
        return Err(CommandError::NotAllowed(msg.into()));
    }
    let mut alerts = current.confirm_quit(now)?;
    let (next, launch_alerts) = open_profile(dir, now)?;
    alerts.extend(launch_alerts);
    *current = next;
    Ok(alerts)
}
