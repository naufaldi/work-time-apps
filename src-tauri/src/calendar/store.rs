//! Where a profile's Calendar connection lives: the token in the OS credential store under a
//! key derived from the profile folder, the connection and the meetings cache as files in that
//! folder. The cache is never part of the engine database, the outbox or sync.

use std::path::{Path, PathBuf};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::filter::CachedMeeting;
use crate::auth::{AuthError, TokenStore, Tokens};

const CONNECTION_FILE: &str = "calendar-connection.json";
const MEETINGS_FILE: &str = "calendar-meetings.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub sub: String,
    pub email: Option<String>,
    pub connected_at_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Cache {
    pub meetings: Vec<CachedMeeting>,
    pub fetched_at_ms: i64,
}

/// The credential-store key for a profile folder: its name plus a digest of the full path,
/// so two data folders (or two profiles) never share a Calendar token.
pub fn token_key(profile: &Path) -> String {
    let name: String = profile
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(80)
        .collect();
    let digest = URL_SAFE_NO_PAD.encode(&Sha256::digest(profile.to_string_lossy().as_bytes())[..6]);
    format!("gcal:{name}-{digest}")
}

fn connection_path(profile: &Path) -> PathBuf {
    profile.join(CONNECTION_FILE)
}

fn meetings_path(profile: &Path) -> PathBuf {
    profile.join(MEETINGS_FILE)
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
}

fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

pub fn read_connection(profile: &Path) -> Option<Connection> {
    read(&connection_path(profile))
}

pub fn write_connection(profile: &Path, c: &Connection) -> Result<(), String> {
    write(&connection_path(profile), c)
}

pub fn read_cache(profile: &Path) -> Option<Cache> {
    read(&meetings_path(profile))
}

pub fn write_cache(profile: &Path, c: &Cache) -> Result<(), String> {
    write(&meetings_path(profile), c)
}

/// Removes the connection and the meetings cache from a profile folder.
pub fn clear(profile: &Path) -> Result<(), String> {
    remove(&meetings_path(profile))?;
    remove(&connection_path(profile))
}

/// macOS Keychain, Windows Credential Manager (Linux kernel keyring for development), with
/// its own entries apart from the Clerk sign-in.
pub struct CalendarKeyring {
    pub service: String,
}

impl CalendarKeyring {
    fn entry(&self, key: &str) -> Result<keyring::Entry, AuthError> {
        keyring::Entry::new(&self.service, key).map_err(|e| AuthError::Storage(e.to_string()))
    }
}

impl TokenStore for CalendarKeyring {
    fn save(&self, key: &str, tokens: &Tokens) -> Result<(), AuthError> {
        let json = serde_json::to_string(tokens).map_err(|e| AuthError::Storage(e.to_string()))?;
        self.entry(key)?
            .set_password(&json)
            .map_err(|e| AuthError::Storage(e.to_string()))
    }

    fn load(&self, key: &str) -> Result<Option<Tokens>, AuthError> {
        match self.entry(key)?.get_password() {
            Ok(json) => Ok(serde_json::from_str(&json).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AuthError::Storage(e.to_string())),
        }
    }

    fn delete(&self, key: &str) -> Result<(), AuthError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AuthError::Storage(e.to_string())),
        }
    }
}
