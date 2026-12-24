import argparse
import hashlib
import os
import re
import subprocess
from pathlib import Path

PRODUCTION_SHA256 = "e2a1a078615fe16dc50aac4850168f8f03642a6fb3e4782a623586e757d7573e"
RELEASE_VERSION_PATTERN = re.compile(
    r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
    r"(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$"
)
PE_SUBSYSTEM_OFFSET = 68
PE32_MAGIC = 0x10B
PE32_PLUS_MAGIC = 0x20B
WINDOWS_GUI_SUBSYSTEM = 2
WINDOWS_CONSOLE_SUBSYSTEM = 3
SUBSYSTEM_NAMES = {
    WINDOWS_GUI_SUBSYSTEM: "windows-gui",
    WINDOWS_CONSOLE_SUBSYSTEM: "windows-console",
}
KEYS = (
    "WORK_TIME_CLERK_ISSUER",
    "WORK_TIME_CLERK_CLIENT_ID",
    "WORK_TIME_CLERK_SIGN_UP_URL",
    "WORK_TIME_SYNC_URL",
)
FORBIDDEN_MARKERS = (
    b"e2e_advance",
    b"e2e_advance_clock",
    b"clock-offset-ms",
    b"WORK_TIME_E2E",
    b"e2e-clock",
    b"update-test.json",
    b"WORK_TIME_PREVIEW",
    b"work-time-sync-staging",
    b"clerk.accounts",
    b"clerk.com",
    b"pk_live",
    b"pk_test",
    b"sk_live",
    b"sk_test",
    b"apps.googleusercontent",
    b"CLERK_SECRET",
)


def fingerprint(settings):
    return hashlib.sha256("\n".join(settings[key] for key in KEYS).encode()).hexdigest()


def production_settings(env, approved):
    settings = {key: env.get(key, "") for key in KEYS}
    for key, value in settings.items():
        if key == "WORK_TIME_CLERK_CLIENT_ID":
            valid = re.fullmatch(r"[A-Za-z0-9_-]+", value)
        else:
            path = "/sign-up" if key == "WORK_TIME_CLERK_SIGN_UP_URL" else ""
            valid = re.fullmatch(r"https://[a-z0-9.-]+\.[a-z]+" + path, value)
            if ".accounts.dev" in value or "staging" in value:
                valid = False
        if not valid:
            raise ValueError(f"Missing or invalid production setting: {key}")
    if fingerprint(settings) != approved:
        raise ValueError(
            "Production account settings have not been approved or have changed"
        )
    return settings


def validate_release_version(version):
    if not isinstance(version, str) or not RELEASE_VERSION_PATTERN.fullmatch(version):
        raise ValueError(f"Invalid release version: {version!r}")
    return version


def prepare_windows_version(version, target_dir=Path("rune/target")):
    path = Path(target_dir) / "windows-version.txt"
    if version is None:
        if path.exists():
            path.unlink()
        return None
    version = validate_release_version(version)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(version + "\n", encoding="utf-8")
    return path


def build_environment(source, production):
    env = {
        key: value for key, value in source.items() if not key.startswith("WORK_TIME_")
    }
    if production:
        if (
            source.get("GITHUB_EVENT_NAME") != "workflow_dispatch"
            or source.get("GITHUB_REF") != "refs/heads/main"
        ):
            raise SystemExit("Production builds require manual dispatch from main")
        env.update(production_settings(source, PRODUCTION_SHA256))
    else:
        env.update(dict.fromkeys(KEYS, ""))
    return env


def verify_payload(payload, settings):
    for key in KEYS:
        if settings[key].encode() not in payload:
            raise SystemExit(f"Packaged release is missing {key}")
    for marker in FORBIDDEN_MARKERS:
        if marker in payload:
            raise SystemExit(f"Unexpected release marker: {marker.decode('ascii')}")


def windows_pe_subsystem(payload):
    if len(payload) < 0x40 or payload[:2] != b"MZ":
        raise SystemExit("Not a Windows PE image: missing DOS header")
    pe_offset = int.from_bytes(payload[0x3C:0x40], "little")
    header_end = pe_offset + 24 + PE_SUBSYSTEM_OFFSET + 2
    if pe_offset < 0x40 or header_end > len(payload):
        raise SystemExit("Truncated Windows PE header")
    if payload[pe_offset : pe_offset + 4] != b"PE\0\0":
        raise SystemExit("Not a Windows PE image: missing PE signature")
    optional_magic = int.from_bytes(payload[pe_offset + 24 : pe_offset + 26], "little")
    if optional_magic not in (PE32_MAGIC, PE32_PLUS_MAGIC):
        raise SystemExit(
            f"Unsupported Windows optional header magic: {optional_magic:#x}"
        )
    subsystem_offset = pe_offset + 24 + PE_SUBSYSTEM_OFFSET
    return int.from_bytes(payload[subsystem_offset : subsystem_offset + 2], "little")


def verify_windows_subsystem(payload, expected=WINDOWS_GUI_SUBSYSTEM):
    subsystem = windows_pe_subsystem(payload)
    if subsystem != expected:
        expected_name = SUBSYSTEM_NAMES.get(expected, str(expected))
        actual_name = SUBSYSTEM_NAMES.get(subsystem, "unknown")
        raise SystemExit(
            f"Windows executable must use the {expected_name} subsystem, "
            f"found {subsystem} ({actual_name})"
        )
    return subsystem


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--production", action="store_true")
    parser.add_argument("--release-version", default=None)
    parser.add_argument("--verify-windows-exe", metavar="PATH")
    parser.add_argument(
        "--expect-subsystem",
        choices=["gui", "console"],
        default="gui",
    )
    args = parser.parse_args()
    if args.verify_windows_exe:
        path = Path(args.verify_windows_exe)
        if not path.is_file() or path.stat().st_size == 0:
            raise SystemExit(f"Missing or empty Windows executable: {path}")
        payload = path.read_bytes()
        expected = (
            WINDOWS_GUI_SUBSYSTEM
            if args.expect_subsystem == "gui"
            else WINDOWS_CONSOLE_SUBSYSTEM
        )
        subsystem = verify_windows_subsystem(payload, expected)
        print(f"windows_subsystem={subsystem} ({SUBSYSTEM_NAMES[subsystem]})")
        print(f"sha256={hashlib.sha256(payload).hexdigest()}")
        return
    if args.release_version is not None:
        validate_release_version(args.release_version)
    if os.name == "nt":
        prepare_windows_version(args.release_version)
    env = build_environment(os.environ, args.production)
    subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--release",
            "-p",
            "work-time-rune",
            "--bin",
            "work-time",
        ],
        cwd="rune",
        env=env,
        check=True,
    )
    binary = "work-time.exe" if os.name == "nt" else "work-time"
    payload = (Path("rune/target/release") / binary).read_bytes()
    verify_payload(payload, env)
    if os.name == "nt":
        subsystem = verify_windows_subsystem(payload)
        print(f"windows_subsystem={subsystem} ({SUBSYSTEM_NAMES[subsystem]})")


if __name__ == "__main__":
    main()
