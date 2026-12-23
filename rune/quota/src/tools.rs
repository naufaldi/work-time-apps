//! Finds the installed tools and asks each for its limits.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::run::{Program, ask_codex, once};
use crate::{Reading, Why, parse};

/// The first agy with `agy usage`. An older one could take the word for a prompt.
const AGY_SINCE: [u32; 3] = [1, 5, 22];

/// Where to look for the tools and how long to wait for them.
#[derive(Clone, Debug)]
pub struct Tools {
    dirs: Vec<PathBuf>,
    pub patience: Duration,
}

impl Tools {
    /// The person's `PATH`, then the folders the tools' installers use: an app opened from the
    /// Dock or Start menu often gets a shorter `PATH` than their terminal.
    pub fn system() -> Self {
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        let var = |name| std::env::var_os(name).map(PathBuf::from);
        if cfg!(windows) {
            dirs.extend(var("APPDATA").map(|d| d.join("npm")));
            dirs.extend(var("LOCALAPPDATA").map(|d| d.join("agy").join("bin")));
            let home = var("USERPROFILE");
            dirs.extend(home.map(|d| d.join(".bun").join("bin")));
        } else {
            if let Some(home) = var("HOME") {
                for d in [".local/bin", ".bun/bin", ".volta/bin", ".npm-global/bin"] {
                    dirs.push(home.join(d));
                }
                let mut nodes: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node"))
                    .map(|all| all.flatten().map(|e| e.path().join("bin")).collect())
                    .unwrap_or_default();
                nodes.sort();
                dirs.extend(nodes.into_iter().rev());
            }
            dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
        }
        Self::within(dirs)
    }

    /// Only these folders. Relative ones are left out: they would depend on where Work Time
    /// was started.
    pub fn within(dirs: Vec<PathBuf>) -> Self {
        Tools {
            dirs: dirs.into_iter().filter(|d| d.is_absolute()).collect(),
            patience: Duration::from_secs(30),
        }
    }

    fn find(&self, name: &str) -> Result<PathBuf, Why> {
        let names: &[String] = &if cfg!(windows) {
            vec![format!("{name}.exe"), format!("{name}.cmd")]
        } else {
            vec![name.to_string()]
        };
        self.dirs
            .iter()
            .flat_map(|d| names.iter().map(move |n| d.join(n)))
            .find(|p| runnable(p))
            .ok_or(Why::NotInstalled)
    }

    fn search(&self) -> OsString {
        std::env::join_paths(&self.dirs).unwrap_or_default()
    }

    pub fn codex(&self, dir: &Path, now: impl Fn() -> i64) -> Reading {
        let (path, search) = (self.find("codex")?, self.search());
        let program = Program {
            path: &path,
            search: &search,
            dir,
        };
        match ask_codex(&program, "account/rateLimits/read", self.patience)? {
            Ok(result) => parse::codex(result, now()),
            Err(m) if m.contains("authentication required") => Err(Why::SignedOut),
            Err(m) if m.contains("unknown variant") => Err(Why::TooOld),
            Err(_) => Err(Why::Unreadable),
        }
    }

    pub fn agy(&self, dir: &Path, now: impl Fn() -> i64) -> Reading {
        let (path, search) = (self.find("agy")?, self.search());
        let program = Program {
            path: &path,
            search: &search,
            dir,
        };
        let version = once(&program, &["--version"], self.patience)?;
        match version_of(&String::from_utf8_lossy(&version.stdout)) {
            Some(v) if version.ok && v >= AGY_SINCE => {}
            Some(_) if version.ok => return Err(Why::TooOld),
            _ => return Err(Why::Unreadable),
        }
        let out = once(&program, &["usage", "--json"], self.patience)?;
        if !out.ok {
            return Err(if out.stderr.to_lowercase().contains("sign in") {
                Why::SignedOut
            } else {
                Why::Unreadable
            });
        }
        parse::agy(&out.stdout, now())
    }
}

fn version_of(words: &str) -> Option<[u32; 3]> {
    words.split_whitespace().find_map(|w| {
        let core = w.trim_start_matches('v').split(['-', '+']).next()?;
        let mut parts = core.split('.').map(|n| n.parse().ok());
        let v = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(v)
    })
}

#[cfg(unix)]
fn runnable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(p: &Path) -> bool {
    p.is_file()
}
