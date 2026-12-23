//! Whether a downloaded setup may run.

use std::fs::File;
use std::path::Path;

use crate::{Problem, Version};

/// Who may sign Work Time's setup, fixed when the app is built and never learned from a
/// download. More than one lets a planned change of identity overlap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Publisher {
    /// The signing certificate's whole subject, as PowerShell prints it.
    pub subject: String,
    /// The provider's durable identity (an extended key usage) when it issues one. Certificates
    /// change often, so no certificate is pinned.
    pub identity: Option<String>,
}

/// The publishers release builds accept. Empty until Work Time has a trusted Windows publisher;
/// while it is empty no update can be installed from inside the app.
pub fn publishers() -> Vec<Publisher> {
    Vec::new()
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

/// Windows' own signature check, with a required RFC 3161 timestamp, plus [`accept`].
pub struct Authenticode {
    pub publishers: Vec<Publisher>,
}

impl Trust for Authenticode {
    fn ready(&self) -> bool {
        cfg!(windows) && !self.publishers.is_empty()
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
