//! The requests Work Time makes: GitHub's public release list, one setup file and its signature.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::owner::{SIGNATURE_MAX, signature_of};
use crate::release::{Listed, newest, setup_name};
use crate::{Problem, Release, Version};

const WAIT: Duration = Duration::from_secs(20);
const LIST_MAX: u64 = 8 * 1024 * 1024;
/// Releases asked for at a time, GitHub's most.
const PAGE: usize = 100;
const PAGES: usize = 10;

/// Where releases are listed and setups are downloaded.
#[derive(Clone, Debug)]
pub struct Source {
    pub list: String,
    /// The folder holding one `v<version>/` folder per release.
    pub files: String,
    /// Plain http, for a loopback test server only.
    pub plain: bool,
}

impl Source {
    pub fn github() -> Self {
        Source {
            list: "https://api.github.com/repos/naufaldi/work-time-apps/releases".into(),
            files: "https://github.com/naufaldi/work-time-apps/releases/download".into(),
            plain: false,
        }
    }

    fn agent(&self) -> ureq::Agent {
        ureq::AgentBuilder::new()
            .timeout_connect(WAIT)
            .timeout_read(WAIT)
            .https_only(!self.plain)
            .user_agent("work-time-updates")
            .build()
    }

    /// The version to offer to a copy at `installed`, if any, out of every release listed.
    pub fn check(&self, installed: &Version) -> Result<Option<Release>, Problem> {
        let mut list = Vec::new();
        for page in 1..=PAGES {
            let more = self.page(page)?;
            let last = more.len() < PAGE;
            list.extend(more);
            if last {
                return Ok(newest(&list, installed));
            }
        }
        // Past the last page looked at, "nothing newer" would be a guess.
        newest(&list, installed).map(Some).ok_or(Problem::Offline)
    }

    fn page(&self, page: usize) -> Result<Vec<Listed>, Problem> {
        let answer = self
            .agent()
            .get(&format!("{}?per_page={PAGE}&page={page}", self.list))
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|_| Problem::Offline)?;
        serde_json::from_reader(answer.into_reader().take(LIST_MAX)).map_err(|_| Problem::Offline)
    }

    /// Saves the release's setup in `dir`, with the owner's signature beside it. The file has its
    /// real name only once every byte the release promised is on disk. `progress` hears the bytes so far.
    pub fn fetch(
        &self,
        release: &Release,
        dir: &Path,
        progress: &dyn Fn(u64),
        wanted: &dyn Fn() -> bool,
    ) -> Result<PathBuf, Problem> {
        let name = setup_name(&release.version);
        let part = dir.join(format!("{name}.part"));
        let url = format!("{}/v{}/{name}", self.files, release.version);
        let get = |url: &str| self.agent().get(url).call().map_err(|_| Problem::Offline);
        let mut signature = Vec::new();
        get(&format!("{url}.minisig"))?
            .into_reader()
            .take(SIGNATURE_MAX)
            .read_to_end(&mut signature)
            .map_err(|_| Problem::Incomplete)?;
        let answer = get(&url)?;
        fs::create_dir_all(dir).map_err(|_| Problem::Storage)?;
        let done = save(answer.into_reader(), &part, release.size, progress, wanted);
        let done = done.and_then(|()| {
            let whole = dir.join(&name);
            fs::write(signature_of(&whole), &signature).map_err(|_| Problem::Storage)?;
            fs::rename(&part, &whole).map_err(|_| Problem::Storage)?;
            Ok(whole)
        });
        if done.is_err() {
            let _ = fs::remove_file(&part);
        }
        done
    }
}

fn save(
    from: impl Read,
    to: &Path,
    size: u64,
    progress: &dyn Fn(u64),
    wanted: &dyn Fn() -> bool,
) -> Result<(), Problem> {
    let mut from = from.take(size + 1);
    let mut file = File::create(to).map_err(|_| Problem::Storage)?;
    let mut buffer = vec![0; 64 * 1024];
    let mut done = 0;
    loop {
        if !wanted() {
            return Err(Problem::Cancelled);
        }
        let n = from.read(&mut buffer).map_err(|_| Problem::Incomplete)?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|_| Problem::Storage)?;
        done += n as u64;
        progress(done.min(size));
    }
    if done != size {
        return Err(Problem::Incomplete);
    }
    file.sync_all().map_err(|_| Problem::Storage)
}
