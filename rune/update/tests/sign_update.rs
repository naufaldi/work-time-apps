//! What the owner sees when a setup isn't ready to sign. The Windows update flow signs a real
//! setup with the real minisign.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

const NAME: &str = "WorkTime-0.1.0-alpha.7-windows-x64-setup.exe";
const PUBLIC: &str = "untrusted comment: minisign public key\n\
                      RWTjHgPq4eHKUOAzejWd1x9lJvHRmORkCfkN7qBDirGftWOAggbdLkBi\n";

/// Made by OpenSSL with a throwaway certificate: signed data, and the same kind of message with
/// a certificate but no signer.
const SIGNED: &[u8] = include_bytes!("fixtures/signed.der");
const CERTIFICATES_ONLY: &[u8] = include_bytes!("fixtures/certificates-only.der");

/// A signature record as signtool writes it: length, revision, kind and `message`, padded.
fn record(message: &[u8]) -> Vec<u8> {
    let size = (8 + message.len()).next_multiple_of(8);
    let mut record = (size as u32).to_le_bytes().to_vec();
    record.extend([0, 2, 2, 0]);
    record.extend(message);
    record.resize(size, 0);
    record
}

fn signed_program() -> Vec<u8> {
    program(&record(SIGNED))
}

fn der(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let value = parts.concat();
    assert!(value.len() < 0x80);
    [&[kind, value.len() as u8], &value[..]].concat()
}

/// Signed data whose one signer has `signature`, with everything else left out.
fn message(signature: &[u8]) -> Vec<u8> {
    let version = der(2, &[&[1]]);
    let signer = der(0x30, &[&version, &der(4, &[signature])]);
    let signed = der(0x30, &[&version, &der(0x31, &[&signer])]);
    let kind = [6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 7, 2];
    der(0x30, &[&kind, &der(0xa0, &[&signed])])
}

/// The smallest 32-bit Windows program header, with `record` as its signature.
fn program(record: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x40;
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x58..0x5a].copy_from_slice(&0x10bu16.to_le_bytes());
    let table = 0x58 + 96 + 32;
    bytes[table..table + 4].copy_from_slice(&0x200u32.to_le_bytes());
    bytes[table + 4..table + 8].copy_from_slice(&(record.len() as u32).to_le_bytes());
    bytes.extend(record);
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
    let (setup, signed, bare) = (dir.join(NAME), signed_program(), program(&[]));

    fs::write(&setup, &signed).unwrap();
    assert!(sign(&setup, &sum(&signed)).contains("couldn't run"));
    assert!(sign(&setup, &sum(&bare)).contains("not the one given"));

    fs::write(&setup, &bare).unwrap();
    assert!(sign(&setup, &sum(&bare)).contains("no Windows signature yet"));
    let good = record(SIGNED);
    let change = |at: usize, to: u8| {
        let mut record = good.clone();
        record[at] = to;
        program(&record)
    };
    let only_a_version = [
        0x30, 0x12, 6, 9, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 1, 7, 2, 0xa0, 5, 0x30, 3, 2, 1, 1,
    ];
    let not_signatures = [
        b"text".to_vec(),
        program(&[0; 32]),
        program(&good[..good.len() / 2]),
        change(1, 0),
        change(6, 1),
        change(22, 1),
        program(&record(&only_a_version)),
        program(&record(CERTIFICATES_ONLY)),
        program(&record(&message(&[]))),
    ];
    for (n, bytes) in not_signatures.iter().enumerate() {
        fs::write(&setup, bytes).unwrap();
        assert!(
            sign(&setup, &sum(bytes)).contains("no Windows signature yet"),
            "{n}"
        );
    }

    // The same small message with a signature in it gets through.
    let small = program(&record(&message(&[1])));
    fs::write(&setup, &small).unwrap();
    assert!(sign(&setup, &sum(&small)).contains("couldn't run"));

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
    let (setup, signed) = (dir.join(NAME), signed_program());
    let signature = dir.join(format!("{NAME}.minisig"));
    fs::write(&setup, &signed).unwrap();
    fs::write(&signature, "earlier").unwrap();
    assert!(sign(&setup, &sum(&signed)).contains("already exists"));
    assert_eq!(fs::read_to_string(signature).unwrap(), "earlier");
}

/// Runs the tool while `meanwhile`, a shell line, happens during signing. The stand-in for
/// minisign hands over what the real one made for this program and key.
#[cfg(unix)]
fn sign_while(dir: &Path, meanwhile: &str) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt;
    let signed = signed_program();
    let setup = dir.join(NAME);
    fs::write(&setup, &signed).unwrap();
    let made = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/program.minisig");
    let minisign = dir.join("minisign");
    // -S -s <key> -m <setup> -x <signature> -t <line>
    let script = format!("#!/bin/sh\ncp '{}' \"$7\"\n{meanwhile}\n", made.display());
    fs::write(&minisign, script).unwrap();
    fs::set_permissions(&minisign, fs::Permissions::from_mode(0o755)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_sign-update"))
        .current_dir(dir)
        .args([NAME, &sum(&signed), "owner.key", "owner.pub", "./minisign"])
        .output()
        .unwrap()
}

#[cfg(unix)]
fn left(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("WorkTime-"))
        .collect();
    names.sort();
    names
}

#[cfg(unix)]
#[test]
fn a_setup_that_changes_or_goes_during_signing_does_not_change_what_is_signed() {
    let signature = format!("{NAME}.minisig");
    for meanwhile in [
        "true".to_owned(),
        format!("echo changed > {NAME}"),
        format!("rm {NAME}"),
    ] {
        let dir = folder("changed");
        let script = format!("cmp -s {NAME} \"$5\" || exit 1\n{meanwhile}");
        let done = sign_while(&dir, &script);
        assert!(done.status.success(), "{meanwhile}: {done:?}");
        let made = include_str!("fixtures/program.minisig");
        assert_eq!(fs::read_to_string(dir.join(&signature)).unwrap(), made);
    }
    // Whatever minisign was made to sign, only a signature of the checked bytes comes out.
    for meanwhile in [
        "echo changed > \"$5\"",
        "echo changed > \"$7\"",
        "rm \"$7\"",
        "exit 1",
    ] {
        let dir = folder("wrong");
        let done = sign_while(&dir, meanwhile);
        assert!(!done.status.success(), "{meanwhile}");
        assert_eq!(left(&dir), [NAME], "{meanwhile}");
    }
}

#[cfg(unix)]
#[test]
fn a_signature_that_appears_during_signing_is_kept() {
    let dir = folder("raced");
    let done = sign_while(&dir, &format!("echo theirs > {NAME}.minisig"));
    assert!(!done.status.success());
    assert_eq!(left(&dir), [NAME.to_owned(), format!("{NAME}.minisig")]);
    let kept = fs::read_to_string(dir.join(format!("{NAME}.minisig"))).unwrap();
    assert_eq!(kept, "theirs\n");
}
