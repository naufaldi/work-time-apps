//! Which release to offer. Only the version, the draft and prerelease marks, the setup's
//! size and whether it has the owner's signature are read from the list; names and addresses are built here, so a list can't point the
//! app anywhere else.

use serde::Deserialize;

use crate::Version;

const PAGE: &str = "https://github.com/naufaldi/work-time-apps/releases";
/// Far above any real setup (17 MB), far below what would fill a disk.
const SIZE_MAX: u64 = 300 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub size: u64,
    /// The owner's signature is there too. Without it the app can only name this version.
    pub signed: bool,
}

#[derive(Deserialize)]
pub struct Listed {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
}

pub fn setup_name(version: &Version) -> String {
    format!("WorkTime-{version}-windows-x64-setup.exe")
}

/// The release's page, for reading what changed or downloading by hand.
pub fn page(version: &Version) -> String {
    format!("{PAGE}/tag/v{version}")
}

pub fn all_pages() -> String {
    PAGE.to_owned()
}

fn offered(listed: &Listed, installed: &Version) -> Option<Release> {
    let version: Version = listed.tag_name.strip_prefix('v')?.parse().ok()?;
    let early = listed.prerelease && !installed.is_prerelease();
    if listed.draft || early || !version.follows(installed) {
        return None;
    }
    let name = setup_name(&version);
    let size = listed.assets.iter().find(|a| a.name == name)?.size;
    let signature = format!("{name}.minisig");
    let signed = listed.assets.iter().any(|a| a.name == signature);
    (1..=SIZE_MAX).contains(&size).then_some(Release {
        version,
        size,
        signed,
    })
}

/// The newest release with a Windows setup that is newer than `installed`. A prerelease copy
/// follows prereleases; a stable copy only stable releases.
pub fn newest(list: &[Listed], installed: &Version) -> Option<Release> {
    list.iter()
        .filter_map(|l| offered(l, installed))
        .max_by(|a, b| a.version.cmp(&b.version))
}
