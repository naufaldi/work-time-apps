//! Whether a downloaded setup may run.

use std::fs::File;
use std::path::Path;

use minisign_verify::PublicKey;
use serde_json::Value;

use crate::owner::Approved;
use crate::{Problem, Version};

/// Who may sign Work Time's setup, fixed when the app is built and never learned from a
/// download. More than one lets a planned change of identity overlap. A foundation signs many
/// projects under one name, so a publisher is never enough without the owner's signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publisher {
    /// The signing certificate's whole subject, as PowerShell prints it.
    pub subject: String,
    /// The provider's durable identity for this project (an extended key usage), for a provider
    /// that gives one. Certificates change often, so no certificate is pinned.
    pub identity: Option<String>,
}

/// The one publisher list, which packaging signs and verifies with too.
const PINNED: &str = include_str!("../../../packaging/rune/windows-trust.json");

/// The publishers release builds accept, as the list was when this copy was built. Without one
/// no update can be installed from inside the app.
pub fn publishers() -> Vec<Publisher> {
    pinned(PINNED)
}

/// A list packaging would refuse trusts no one: the same rules as `load_trust` in
/// `packaging/rune/windows_signing.py`, and one bad entry refuses all of them.
pub(crate) fn pinned(json: &str) -> Vec<Publisher> {
    let list = || {
        let json: Value = serde_json::from_str(json).ok()?;
        let entries = fields(&json, ["publishers"])?[0].as_array()?;
        let mut found = Vec::new();
        for entry in entries {
            let publisher = publisher(entry)?;
            if found.contains(&publisher) {
                return None;
            }
            found.push(publisher);
        }
        Some(found)
    };
    list().unwrap_or_default()
}

fn publisher(entry: &Value) -> Option<Publisher> {
    let [subject, identity] = fields(entry, ["subject", "identity"])?;
    let subject = subject.as_str()?;
    if subject.is_empty() || subject != subject.trim() {
        return None;
    }
    let number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let identity = match identity {
        Value::Null => None,
        id => {
            let id = id.as_str()?;
            if !id.contains('.') || !id.split('.').all(number) {
                return None;
            }
            Some(id.to_owned())
        }
    };
    Some(Publisher {
        subject: subject.to_owned(),
        identity,
    })
}

/// The values of an object that has exactly these keys.
pub(crate) fn fields<'a, const N: usize>(
    json: &'a Value,
    keys: [&str; N],
) -> Option<[&'a Value; N]> {
    let object = json.as_object().filter(|o| o.len() == N)?;
    let mut found = [json; N];
    for (at, key) in found.iter_mut().zip(keys) {
        *at = object.get(key)?;
    }
    Some(found)
}

/// What a signed setup says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Signed {
    pub subject: String,
    pub identities: Vec<String>,
    pub product: String,
    pub version: String,
    pub file_name: String,
}

/// The last step after the owner's and Windows' signatures were accepted: the right publisher,
/// and the version of Work Time that was offered. A genuine older setup under a newer name is
/// refused here.
pub fn accept(
    _: &Approved,
    signed: &Signed,
    publishers: &[Publisher],
    version: &Version,
) -> Result<(), Problem> {
    let known = publishers.iter().any(|p| {
        p.subject == signed.subject
            && p.identity
                .as_ref()
                .is_none_or(|id| signed.identities.contains(id))
    });
    let ours = signed.product == "Work Time"
        && signed.version == version.to_string()
        && signed.file_name == crate::release::setup_name(version);
    if known && ours {
        Ok(())
    } else {
        Err(Problem::Untrusted)
    }
}

/// A setup that passed, held so nothing can change or replace it until this is dropped.
#[derive(Debug)]
pub struct Held {
    _file: File,
}

impl Held {
    pub fn new(file: File) -> Self {
        Held { _file: file }
    }
}

pub trait Trust: Send + Sync {
    /// Whether this build could accept any setup at all.
    fn ready(&self) -> bool;
    fn check(&self, setup: &Path, version: &Version) -> Result<Held, Problem>;
}

/// The owner's signature, then Windows' own signature check with a required RFC 3161 timestamp,
/// then [`accept`].
pub struct Authenticode {
    pub publishers: Vec<Publisher>,
    pub owner: Vec<PublicKey>,
}

impl Authenticode {
    /// What this build was made to trust.
    pub fn pinned() -> Self {
        Authenticode {
            publishers: publishers(),
            owner: crate::owner::keys(),
        }
    }
}

impl Trust for Authenticode {
    fn ready(&self) -> bool {
        cfg!(windows) && !self.publishers.is_empty() && !self.owner.is_empty()
    }

    fn check(&self, setup: &Path, version: &Version) -> Result<Held, Problem> {
        let file = crate::apply::hold(setup).map_err(|_| Problem::Storage)?;
        let approved = crate::owner::approve_saved(&file, setup, &self.owner, version)?;
        accept(&approved, &signed(&file, setup)?, &self.publishers, version)?;
        Ok(Held::new(file))
    }
}

#[cfg(windows)]
use windows::signed;

/// Only Windows can check its signatures.
#[cfg(not(windows))]
fn signed(_: &File, _: &Path) -> Result<Signed, Problem> {
    Err(Problem::Untrusted)
}

#[cfg(windows)]
mod windows;
