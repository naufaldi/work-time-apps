//! Whether a downloaded setup may run.

use std::fs::File;
use std::path::Path;

use serde::Deserialize;

use crate::{Problem, Version};

/// Who may sign Work Time's setup, fixed when the app is built and never learned from a
/// download. More than one lets a planned change of identity overlap.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publisher {
    /// The signing certificate's whole subject, as PowerShell prints it.
    pub subject: String,
    /// The provider's durable identity for this project (an extended key usage). Certificates
    /// change often, so no certificate is pinned. Without one the publisher signs, but no update
    /// installs: see [`Publisher::is_only_us`].
    pub identity: Option<String>,
}

/// Azure Artifact Signing's name for one Public Trust certificate profile is this and four
/// numbers.
const PROFILE: &str = "1.3.6.1.4.1.311.97.";
const PROFILE_PARTS: usize = 4;

impl Publisher {
    /// Whether this can name Work Time alone. A subject can't: a signing foundation signs many
    /// projects under one, and what a file says about itself is only as good as the checks each
    /// of them went through. Neither can an identity others share, such as "code signing" or the
    /// ones under `…97.1`, which mark a kind of certificate or a subscriber. Any form not known
    /// here is refused. That the profile signs nothing but Work Time is for whoever pins it to
    /// make sure of; no number shows it.
    pub fn is_only_us(&self) -> bool {
        self.identity.as_ref().is_some_and(|id| {
            id.strip_prefix(PROFILE).is_some_and(|profile| {
                let parts: Vec<Option<u32>> = profile.split('.').map(|p| p.parse().ok()).collect();
                parts.len() == PROFILE_PARTS
                    && parts.iter().all(Option::is_some)
                    && parts[0] != Some(1)
            })
        })
    }
}

/// The one publisher list, which packaging signs and verifies with too.
const PINNED: &str = include_str!("../../../packaging/rune/windows-trust.json");

/// The publishers release builds accept, as the list was when this copy was built. Without one
/// that [`Publisher::is_only_us`] no update can be installed from inside the app.
pub fn publishers() -> Vec<Publisher> {
    pinned(PINNED)
}

/// A list that isn't exactly in the agreed form trusts no one.
pub(crate) fn pinned(json: &str) -> Vec<Publisher> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct List {
        publishers: Vec<Publisher>,
    }
    serde_json::from_str::<List>(json).map_or_else(|_| Vec::new(), |list| list.publishers)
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

/// The last step after Windows accepted the signature: the right publisher, and the version of
/// Work Time that was offered. A genuine older setup under a newer name is refused here.
pub fn accept(signed: &Signed, publishers: &[Publisher], version: &Version) -> Result<(), Problem> {
    let known = publishers.iter().any(|p| {
        p.is_only_us()
            && p.subject == signed.subject
            && p.identity
                .as_ref()
                .is_some_and(|id| signed.identities.contains(id))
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

/// Windows' own signature check, with a required RFC 3161 timestamp, plus [`accept`].
pub struct Authenticode {
    pub publishers: Vec<Publisher>,
}

impl Trust for Authenticode {
    fn ready(&self) -> bool {
        cfg!(windows) && self.publishers.iter().any(Publisher::is_only_us)
    }

    #[cfg(windows)]
    fn check(&self, setup: &Path, version: &Version) -> Result<Held, Problem> {
        let file = crate::apply::hold(setup).map_err(|_| Problem::Storage)?;
        let signed = windows::signed(&file, setup)?;
        accept(&signed, &self.publishers, version)?;
        Ok(Held::new(file))
    }

    #[cfg(not(windows))]
    fn check(&self, _: &Path, _: &Version) -> Result<Held, Problem> {
        Err(Problem::Untrusted)
    }
}

#[cfg(windows)]
mod windows;
