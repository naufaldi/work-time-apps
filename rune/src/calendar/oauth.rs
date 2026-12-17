//! The loopback browser round trip and token storage the Calendar grant needs, ported from
//! main's `src-tauri/src/auth.rs` (b0015af). Tokens never leave Rust: they live in the OS
//! credential store and are never shown, logged or handed to the window.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use super::CalendarError;

/// An OAuth grant. `Debug` prints nothing of it.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<i64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens { .. }")
    }
}

/// Where a grant is kept. Errors are messages for the person, never token contents.
pub trait TokenStore: Send + Sync {
    fn save(&self, key: &str, tokens: &Tokens) -> Result<(), String>;
    fn load(&self, key: &str) -> Result<Option<Tokens>, String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// macOS Keychain, Windows Credential Manager (the Linux kernel keyring for development),
/// under the app identifier, with entries apart from the Work Time sign-in.
pub struct KeyringStore {
    pub service: String,
}

impl KeyringStore {
    fn entry(&self, key: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, key).map_err(|e| e.to_string())
    }
}

impl TokenStore for KeyringStore {
    fn save(&self, key: &str, tokens: &Tokens) -> Result<(), String> {
        let json = serde_json::to_string(tokens).map_err(|e| e.to_string())?;
        self.entry(key)?
            .set_password(&json)
            .map_err(|e| e.to_string())
    }

    fn load(&self, key: &str) -> Result<Option<Tokens>, String> {
        match self.entry(key)?.get_password() {
            Ok(json) => Ok(serde_json::from_str(&json).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// A process-local store, for tests and headless renders only.
#[derive(Default)]
pub struct MemoryStore(std::sync::Mutex<std::collections::HashMap<String, Tokens>>);

impl TokenStore for MemoryStore {
    fn save(&self, key: &str, tokens: &Tokens) -> Result<(), String> {
        self.0
            .lock()
            .map_err(|_| "poisoned".to_string())?
            .insert(key.into(), tokens.clone());
        Ok(())
    }
    fn load(&self, key: &str) -> Result<Option<Tokens>, String> {
        Ok(self
            .0
            .lock()
            .map_err(|_| "poisoned".to_string())?
            .get(key)
            .cloned())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        self.0
            .lock()
            .map_err(|_| "poisoned".to_string())?
            .remove(key);
        Ok(())
    }
}

pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("OS random source unavailable");
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    Error(String),
}

/// Parses `GET /callback?...` and checks `state` before anything else is trusted.
pub fn parse_callback(
    request_line: &str,
    expected_state: &str,
) -> Option<Result<Callback, CalendarError>> {
    let mut parts = request_line.split_whitespace();
    if parts.next() != Some("GET") {
        return None;
    }
    let target = parts.next()?;
    let url = Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if url.path() != "/callback" {
        return None;
    }
    let get = |k: &str| {
        url.query_pairs()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.into_owned())
    };
    if get("state").as_deref() != Some(expected_state) {
        return Some(Err(CalendarError::StateMismatch));
    }
    if let Some(err) = get("error") {
        return Some(Ok(Callback::Error(err)));
    }
    get("code").map(|c| Ok(Callback::Code(c)))
}

pub fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Work Time</title><body style=\"font:16px system-ui;margin:15vh auto;max-width:28rem;text-align:center;color:#17171c;background:#f6f2e9\"><h1 style=\"font-size:22px\">{body}</h1><p>You can close this tab and return to Work Time.</p></body>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{page}",
        page.len()
    );
}

const CALLBACK_MAX_BYTES: usize = 8 * 1024;
const CALLBACK_READ_LIMIT: Duration = Duration::from_secs(3);

/// Reads the first request line with a byte cap and one deadline for the whole read, so a
/// slow or silent connection can't hold the connect past a cancel or timeout.
pub fn read_request_line(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    let end = Instant::now() + CALLBACK_READ_LIMIT;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let left = end.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(2).position(|w| w == b"\r\n") {
            return String::from_utf8(buf[..i].to_vec()).ok();
        }
        if buf.len() >= CALLBACK_MAX_BYTES {
            return None;
        }
    }
}
