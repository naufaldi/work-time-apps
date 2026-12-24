//! What the owner sees when a setup isn't ready to sign. The Windows update flow signs a real
//! setup with the real minisign.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const NAME: &str = "WorkTime-0.1.0-alpha.7-windows-x64-setup.exe";
const PUBLIC: &str = "untrusted comment: minisign public key\n\
                      RWRw+4oTLeM413nNmSqLbABxBAq1W5CjvSOhhoWe98Rr9qPU/ts3Lq4e\n";

/// The smallest 32-bit Windows program header, with a signature of `signature` bytes.
fn program(signature: u32) -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x40;
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x58..0x5a].copy_from_slice(&0x10bu16.to_le_bytes());
    let table = 0x58 + 96 + 32;
    bytes[table..table + 4].copy_from_slice(&0x1f0u32.to_le_bytes());
    bytes[table + 4..table + 8].copy_from_slice(&signature.to_le_bytes());
    bytes
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sign-update-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("owner.pub"), PUBLIC).unwrap();
    dir
}

/// Runs the tool with a minisign that doesn't exist, so only a setup that passed every check
/// gets as far as needing one.
fn sign(setup: &Path, sum: &str) -> String {
    let dir = setup.parent().unwrap();
    let done = Command::new(env!("CARGO_BIN_EXE_sign-update"))
        .arg(setup)
        .arg(sum)
        .args(["owner.key", "owner.pub", "./no-minisign-here"].map(|f| dir.join(f)))
        .output()
        .unwrap();
    assert!(!done.status.success());
    String::from_utf8(done.stderr).unwrap()
}

fn sum(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|b| format!("{b:02X}")).collect()
}

#[test]
fn only_the_verified_windows_signed_release_setup_reaches_minisign() {
    let dir = folder("order");
    let (setup, signed, bare) = (dir.join(NAME), program(16), program(0));

    fs::write(&setup, &signed).unwrap();
    assert!(sign(&setup, &sum(&signed)).contains("couldn't run"));
    assert!(sign(&setup, &sum(&bare)).contains("not the one given"));

    fs::write(&setup, &bare).unwrap();
    assert!(sign(&setup, &sum(&bare)).contains("no Windows signature yet"));
    fs::write(&setup, "text").unwrap();
    assert!(sign(&setup, &sum(b"text")).contains("no Windows signature yet"));

    for name in [
        "setup.exe",
        "WorkTime-0.1.0-alpha.7-windows-x64.exe",
        "WorkTime-1-windows-x64-setup.exe",
    ] {
        let other = dir.join(name);
        fs::write(&other, &signed).unwrap();
        assert!(
            sign(&other, &sum(&signed)).contains("isn't named like"),
            "{name}"
        );
    }
    assert!(!dir.join(format!("{NAME}.minisig")).exists());
}

#[test]
fn a_signature_that_is_already_there_is_kept() {
    let dir = folder("kept");
    let (setup, signed) = (dir.join(NAME), program(16));
    let signature = dir.join(format!("{NAME}.minisig"));
    fs::write(&setup, &signed).unwrap();
    fs::write(&signature, "earlier").unwrap();
    assert!(sign(&setup, &sum(&signed)).contains("already exists"));
    assert_eq!(fs::read_to_string(signature).unwrap(), "earlier");
}
