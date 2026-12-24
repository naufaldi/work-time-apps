//! The owner's own signature on a setup, made offline with minisign after Windows signing. A
//! signing foundation signs many projects under one name; only this key says "Work Time".

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use serde_json::Value;

use crate::{Problem, Version, release};

/// Far above a real signature (about 350 bytes).
pub(crate) const SIGNATURE_MAX: u64 = 4096;
/// How every Ed25519 minisign key starts. minisign's other kind isn't accepted.
const ED25519: &str = "RW";

const PINNED: &str = include_str!("../owner-keys.json");

/// The keys release builds accept, as the list was when this copy was built, never learned from
/// a download. More than one lets a planned change of key overlap. Without one no update can be
/// installed from inside the app.
pub fn keys() -> Vec<PublicKey> {
    pinned(PINNED)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    keys: Vec<String>,
}

/// A list with anything unexpected in it, or a field twice, trusts no key.
pub(crate) fn pinned(json: &str) -> Vec<PublicKey> {
    let list = || {
        let List { keys } = serde_json::from_str(json).ok()?;
        // Reading into a struct also takes a plain array.
        serde_json::from_str::<Value>(json).ok()?.as_object()?;
        let mut found = Vec::new();
        for entry in keys {
            let key = key(&entry)?;
            if found.contains(&key) {
                return None;
            }
            found.push(key);
        }
        Some(found)
    };
    list().unwrap_or_default()
}

/// One public key, as the last line of minisign's `.pub` file.
pub fn key(line: &str) -> Option<PublicKey> {
    line.starts_with(ED25519)
        .then(|| PublicKey::from_base64(line).ok())
        .flatten()
}

/// What the owner signs along with the bytes, so a signature fits one release and one file.
pub fn statement(version: &Version) -> String {
    let setup = release::setup_name(version);
    format!("naufaldi/work-time-apps v{version} windows-x64-setup {setup}")
}

/// Where a setup's signature is: beside it.
pub fn signature_of(setup: &Path) -> PathBuf {
    let mut name = OsString::from(setup);
    name.push(".minisig");
    name.into()
}

/// Proof that the owner signed a setup. Only [`approve`] makes one.
#[derive(Debug, PartialEq, Eq)]
pub struct Approved(());

/// Checks the owner's `signature` over all of `setup` as `version`.
pub fn approve(
    mut setup: &File,
    signature: &str,
    keys: &[PublicKey],
    version: &Version,
) -> Result<Approved, Problem> {
    let signature = Signature::decode(signature).map_err(|_| Problem::Untrusted)?;
    if signature.trusted_comment() != statement(version) {
        return Err(Problem::Untrusted);
    }
    // minisign's old format, which signs the bytes without hashing them first, has no stream.
    let mut checks: Vec<_> = keys
        .iter()
        .filter_map(|key| key.verify_stream(&signature).ok())
        .collect();
    let mut buffer = vec![0; 64 * 1024];
    setup.rewind().map_err(|_| Problem::Storage)?;
    loop {
        let n = setup.read(&mut buffer).map_err(|_| Problem::Storage)?;
        if n == 0 {
            break;
        }
        for check in &mut checks {
            check.update(&buffer[..n]);
        }
    }
    setup.rewind().map_err(|_| Problem::Storage)?;
    if checks.iter_mut().any(|check| check.finalize().is_ok()) {
        Ok(Approved(()))
    } else {
        Err(Problem::Untrusted)
    }
}

/// [`approve`] with the signature saved beside `path`, the open `setup`.
pub(crate) fn approve_saved(
    setup: &File,
    path: &Path,
    keys: &[PublicKey],
    version: &Version,
) -> Result<Approved, Problem> {
    let mut signature = String::new();
    File::open(signature_of(path))
        .and_then(|f| f.take(SIGNATURE_MAX).read_to_string(&mut signature))
        .map_err(|_| Problem::Untrusted)?;
    approve(setup, &signature, keys, version)
}
