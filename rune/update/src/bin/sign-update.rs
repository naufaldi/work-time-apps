//! The owner's tool: signs a finished Windows setup as a Work Time update with the official
//! minisign program. Meant for an offline computer; see docs/update-signing.md. It makes, stores
//! and sends no key.

use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use sha2::{Digest, Sha256};
use work_time_update::{Version, apply, owner, release};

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

    let bytes = fs::read(setup)?;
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

    // minisign gets a copy of the bytes checked above, in a folder of its own, and its signature
    // leaves that folder only once it is good. The file given can change meanwhile.
    let desk = Desk::beside(setup)?;
    let (copy, made) = (desk.0.join("setup.exe"), desk.0.join("setup.exe.minisig"));
    fs::write(&copy, &bytes)?;
    let held = apply::hold(&copy)?;
    let statement = owner::statement(&version);
    println!("Signing {statement}");
    let status = Command::new(&program)
        .arg("-S")
        .arg("-s")
        .arg(secret)
        .arg("-m")
        .arg(&copy)
        .arg("-x")
        .arg(&made)
        .args(["-t", &statement])
        .status()
        .map_err(|e| format!("couldn't run {}: {e}", program.display()))?;
    let text = fs::read_to_string(&made).unwrap_or_default();
    let good = status.success()
        && fs::read(&copy)? == bytes
        && owner::approve(&held, &text, std::slice::from_ref(&key), &version).is_ok();
    if !good {
        return Err("minisign failed, or the two keys aren't a pair".into());
    }
    let mut out = File::create_new(&signature)
        .map_err(|e| format!("couldn't create {}: {e}", signature.display()))?;
    if let Err(e) = out.write_all(text.as_bytes()).and_then(|()| out.sync_all()) {
        drop(out);
        let _ = fs::remove_file(&signature);
        return Err(e.into());
    }
    if !owner::keys().contains(&key) {
        println!("Note: this key isn't in owner-keys.json, so no app built from here accepts it.");
    }
    Ok(format!("Signed: {}", signature.display()))
}

fn version(setup: &Path) -> Option<Version> {
    let name = setup.file_name()?.to_str()?;
    let version: Version = name
        .strip_prefix("WorkTime-")?
        .strip_suffix("-windows-x64-setup.exe")?
        .parse()
        .ok()?;
    (release::setup_name(&version) == name).then_some(version)
}

/// A new folder beside the setup, gone again when the tool ends.
struct Desk(PathBuf);

impl Desk {
    fn beside(setup: &Path) -> Result<Self> {
        let mut name = OsString::from(setup);
        name.push(format!(".signing-{}", std::process::id()));
        fs::create_dir(&name)?;
        #[cfg(unix)]
        fs::set_permissions(&name, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        Ok(Desk(name.into()))
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Whether a Windows program carries an Authenticode signature. Packaging checks that it is a
/// good one; its SHA-256 ties the two together.
fn windows_signed(bytes: &[u8]) -> bool {
    signature_table(bytes).is_some_and(is_authenticode)
}

fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(four.try_into().ok()?)).ok()
}

fn signature_table(bytes: &[u8]) -> Option<&[u8]> {
    let header = number(bytes, 0x3c)?;
    let program = bytes.get(header..)?;
    if !bytes.starts_with(b"MZ") || !program.starts_with(b"PE\0\0") {
        return None;
    }
    // The fifth data directory, which comes later in 64-bit programs.
    let entry = match number(program, 24)? & 0xffff {
        0x10b => 24 + 96 + 4 * 8,
        0x20b => 24 + 112 + 4 * 8,
        _ => return None,
    };
    let (at, size) = (number(program, entry)?, number(program, entry + 4)?);
    bytes.get(at..at.checked_add(size)?)
}

/// Whether the table's first record is Authenticode's (its length, revision 2.0, the PKCS#7
/// kind) and holds a signer with a signature.
fn is_authenticode(table: &[u8]) -> bool {
    const REVISION_AND_KIND: [u8; 4] = [0, 2, 2, 0];
    const SIGNED_DATA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 7, 2];
    const SEQUENCE: u8 = 0x30;
    const SET: u8 = 0x31;
    const OCTETS: u8 = 0x04;
    let signer = || {
        let record = table.get(..number(table, 0)?)?;
        if record.get(4..8)? != REVISION_AND_KIND {
            return None;
        }
        let (SEQUENCE, outer, _) = der(record.get(8..)?)? else {
            return None;
        };
        let [(6, SIGNED_DATA), (0xa0, content)] = elements(outer)?[..] else {
            return None;
        };
        let [(SEQUENCE, signed)] = elements(content)?[..] else {
            return None;
        };
        // The signers come last.
        let (SET, signers) = elements(signed)?.pop()? else {
            return None;
        };
        let (SEQUENCE, signer) = *elements(signers)?.first()? else {
            return None;
        };
        elements(signer)
    };
    signer().is_some_and(|parts| parts.iter().any(|(k, v)| *k == OCTETS && !v.is_empty()))
}

/// The DER elements that make up all of `bytes`: each one's kind and value.
fn elements(mut bytes: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut found = Vec::new();
    while !bytes.is_empty() {
        let (kind, value, rest) = der(bytes)?;
        found.push((kind, value));
        bytes = rest;
    }
    Some(found)
}

/// The DER element `bytes` starts with: its kind, its value and what follows.
fn der(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&kind, rest) = bytes.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (size, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let (size, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
        if size.is_empty() || size.len() > 4 {
            return None;
        }
        let size = size.iter().fold(0, |n, b| n << 8 | usize::from(*b));
        (size, rest)
    };
    let (value, rest) = rest.split_at_checked(size)?;
    Some((kind, value, rest))
}
