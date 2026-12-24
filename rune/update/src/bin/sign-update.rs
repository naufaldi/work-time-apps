//! The owner's tool: signs a finished Windows setup as a Work Time update with the official
//! minisign program. Meant for an offline computer; see docs/update-signing.md. It makes, stores
//! and sends no key.

use std::error::Error;
use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use sha2::{Digest, Sha256};
use work_time_update::{Version, owner, release};

const USAGE: &str = "sign-update <setup> <its SHA-256> <minisign secret key> <minisign public key> [minisign program]";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    match run() {
        Ok(done) => {
            println!("{done}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("Not signed: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let (setup, expected, secret, public, program) = match args.as_slice() {
        [setup, sum, secret, public] => (setup, sum, secret, public, "minisign".into()),
        [setup, sum, secret, public, program] => (setup, sum, secret, public, program.clone()),
        _ => return Err(format!("usage: {USAGE}").into()),
    };
    let version = version(setup).ok_or("the file isn't named like a release's Windows setup")?;
    let signature = owner::signature_of(setup);
    if signature.exists() {
        return Err(format!("{} already exists", signature.display()).into());
    }
    let key = fs::read_to_string(public)
        .ok()
        .and_then(|k| owner::key(k.lines().last()?.trim()))
        .ok_or("the public key isn't a minisign Ed25519 key (minisign -G -E)")?;

    let mut file = File::open(setup)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let sum: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !expected
        .to_str()
        .is_some_and(|e| e.eq_ignore_ascii_case(&sum))
    {
        return Err(format!("the setup's SHA-256 is {sum}, not the one given").into());
    }
    if !windows_signed(&bytes) {
        return Err("the setup has no Windows signature yet. Sign it for Windows first".into());
    }

    let statement = owner::statement(&version);
    println!("Signing {statement}");
    let status = Command::new(&program)
        .arg("-S")
        .arg("-s")
        .arg(secret)
        .arg("-m")
        .arg(setup)
        .arg("-x")
        .arg(&signature)
        .args(["-t", &statement])
        .status()
        .map_err(|e| format!("couldn't run {}: {e}", program.display()))?;
    // The app's own check, on the file as it is now.
    let good = status.success()
        && fs::read(setup)? == bytes
        && fs::read_to_string(&signature)
            .is_ok_and(|s| owner::approve(&file, &s, std::slice::from_ref(&key), &version).is_ok());
    if !good {
        let _ = fs::remove_file(&signature);
        return Err("minisign failed, the keys aren't a pair, or the setup changed".into());
    }
    if !owner::keys().contains(&key) {
        println!("Note: this key isn't in owner-keys.json, so no app built from here accepts it.");
    }
    Ok(format!("Signed: {}", signature.display()))
}

fn version(setup: &std::path::Path) -> Option<Version> {
    let name = setup.file_name()?.to_str()?;
    let version: Version = name
        .strip_prefix("WorkTime-")?
        .strip_suffix("-windows-x64-setup.exe")?
        .parse()
        .ok()?;
    (release::setup_name(&version) == name).then_some(version)
}

/// Whether a Windows program carries a signature at all. Packaging checks that it is a good one;
/// its SHA-256 ties the two together.
fn windows_signed(bytes: &[u8]) -> bool {
    let number = |at: usize| {
        let four = bytes.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes(four.try_into().ok()?) as usize)
    };
    let table = || {
        let header = number(0x3c)?;
        if bytes.get(..2)? != b"MZ" || bytes.get(header..header.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        // The fifth data directory, which comes later in 64-bit programs.
        let start = match number(header + 24)? & 0xffff {
            0x10b => header + 24 + 96 + 4 * 8,
            0x20b => header + 24 + 112 + 4 * 8,
            _ => return None,
        };
        Some((number(start)?, number(start + 4)?))
    };
    table().is_some_and(|(at, size)| {
        at > 0 && size > 0 && at.checked_add(size).is_some_and(|end| end <= bytes.len())
    })
}
