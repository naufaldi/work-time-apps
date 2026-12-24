//! Newer Work Time versions for the Windows per-user setup, with no UI.
//!
//! - [`release`] picks the version to offer from GitHub's public release list.
//! - [`download`] fetches its setup into the updates folder.
//! - [`owner`] checks the owner's offline signature on a setup.
//! - [`trust`] decides whether a setup may run: that signature, and a Windows-trusted one by a
//!   publisher this build already names, on a file that says it is this version of Work Time.
//! - [`installed`] tells a copy the setup installed from a portable one.
//! - [`apply`] is the small process that swaps the app while it is closed and opens it again.

pub mod apply;
pub mod download;
pub mod installed;
pub mod owner;
pub mod release;
pub mod trust;
pub mod version;

#[cfg(test)]
mod tests;

pub use release::Release;
pub use version::Version;

use serde::{Deserialize, Serialize};

/// Why an update stopped. The installed version keeps working in every case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// The release list or the download couldn't be reached.
    Offline,
    /// The download ended early or isn't the size the release says.
    Incomplete,
    /// The setup isn't signed by Work Time's owner and publisher, was changed, or is another
    /// version.
    Untrusted,
    /// Windows couldn't find out whether the signature is still good.
    Unconfirmed,
    /// The update couldn't be saved on this computer.
    Storage,
    /// Work Time was still running when the setup was due.
    StillOpen,
    /// The setup ran and didn't finish.
    Setup,
    /// The person stopped it.
    Cancelled,
}
