import argparse
import hashlib
import re
import shutil
import zipfile
from pathlib import Path

import windows_signing as signing

REPOSITORY = "naufaldi/work-time-apps"
VERSION_PATTERN = re.compile(
    r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
    r"(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$"
)
RELEASE_HIGHLIGHTS = {
    "0.1.0-alpha.4": (
        "Space pauses and resumes focus without opening Sign in.",
        "Today shows positive sub-minute effort and partial credit for very short focus.",
        "The Today `T` keycap appears only on Scene, where `T` works.",
        "`Finish now (partial)` stops a running or paused focus from Scene and keeps the time actually worked.",
        "Compact navigation keeps the live timer visible across tabs, including while paused.",
        'Today says "Nothing left open" when every to-do is done and keeps completed work visible.',
        "History's empty state names focus instead of drinks.",
    ),
    "0.1.0-alpha.5": (
        "Activity is a main tab beside History, with clearer off, empty and paused states, week navigation that still reaches saved weeks while tracking is off, and a scrollable weekly ledger.",
        "Today can show optional AI usage limits reported by Codex, Claude Code and agy, off until enabled for each tool; readings appear only while current and never count as focus. Claude Code shares limits only after you add its status-line command.",
        'The Account panel shows "Last synced 30 min ago" from confirmed server contact (or "No sync confirmed yet"), keeps it per account across restarts, and states the automatic sync timing.',
        "Water reminder previews use the local calendar so the next reminder time stays correct across daylight-saving changes.",
        "The notification bell says when Windows Do not disturb is silencing alerts, notifications and Calendar recheck when the window regains focus, and enabled Codex limits recheck on return (at most every 10 minutes).",
        "Windows sign-in completes the local callback before closing the browser connection, so the browser returns without a connection reset.",
    ),
    "0.1.0-alpha.6": (
        "Tidy up on Today deletes one or several to-dos at once, open or done. Focus time already recorded for them stays in History.",
        "Leaving Tidy up by keyboard keeps the focused control in view, and quick-add prompts are easier to read.",
        "The account control stays visible as the window narrows.",
        "On a Mac, the header leaves room for the close, minimize and zoom buttons. In narrow windows, the water reminder no longer covers the header.",
        "Windows setup asks you to quit Work Time from the tray before it replaces anything, so an upgrade no longer stops with a DeleteFile error.",
        "Windows setup offers two separate choices when it finishes: open Work Time now, and start it when you sign in to Windows (off by default).",
        "Copies installed by the Windows setup read GitHub's public release list at launch and about every 12 hours, and show when a newer version is out. This build opens the release page; it never installs an update itself. Portable, macOS and Linux copies do not check.",
        "The timer and sync do less work, most noticeably with a long history. Existing profiles are upgraded the first time this build opens them, so back up first.",
    ),
}
RELEASE_HIGHLIGHT_INTROS = {
    "0.1.0-alpha.4": "The seven audit fixes in this build:",
}
NO_UPDATE_CHECK = {"0.1.0-alpha.4", "0.1.0-alpha.5"}
DEFAULT_HIGHLIGHT_INTRO = "Highlights in this alpha build:"


def validate_version(version):
    if not VERSION_PATTERN.fullmatch(version) or version.startswith("v"):
        raise ValueError(f"Invalid release version: {version!r}")
    return version


def asset_names(version):
    version = validate_version(version)
    return {
        "windows_setup": f"WorkTime-{version}-windows-x64-setup.exe",
        "windows_exe": f"WorkTime-{version}-windows-x64.exe",
        "windows_licenses": f"WorkTime-{version}-windows-x64-LICENSES.zip",
        "macos_dmg": f"WorkTime-{version}-macos-arm64.dmg",
        "linux_appimage": f"WorkTime-{version}-linux-x64.AppImage",
        "install_notes": "INSTALL.md",
        "checksums": "SHA256SUMS.txt",
    }


def release_highlights(version):
    return RELEASE_HIGHLIGHTS.get(validate_version(version), ())


def install_notes(version, publisher_subject=None):
    version = validate_version(version)
    names = asset_names(version)
    base = f"https://github.com/{REPOSITORY}/releases/download/v{version}"
    highlights = release_highlights(version)
    highlights_section = ""
    if highlights:
        items = "\n".join(f"- {item}" for item in highlights)
        intro = RELEASE_HIGHLIGHT_INTROS.get(version, DEFAULT_HIGHLIGHT_INTRO)
        highlights_section = f"""
## What's new in this alpha

{intro}

{items}

Windows release builds use the GUI subsystem (no console window), and the optional per-user setup adds Start menu shortcuts.
"""
    updates = (
        "There are no auto-updates."
        if version in NO_UPDATE_CHECK
        else "Nothing installs updates by itself: an installed Windows copy only shows "
        "that a newer version is out."
    )
    if publisher_subject is None:
        windows_setup_signing = "Not code-signed."
        windows_exe_signing = "Not code-signed."
        windows_verify_signing = (
            "Verify the SHA-256. The setup and exe are unsigned, so Windows SmartScreen "
            "may warn. Do not disable SmartScreen or other security settings; if it "
            "blocks the download or launch, stop."
        )
        windows_signing_limits = (
            "Windows is unsigned and macOS is ad hoc signed only (not notarized); "
            f"Linux is unsigned. {updates} Keep backups of your Work Time data."
        )
    else:
        windows_setup_signing = f"Authenticode-signed by {publisher_subject}."
        windows_exe_signing = f"Authenticode-signed by {publisher_subject}."
        windows_verify_signing = (
            f"Verify the SHA-256 and check the signer is {publisher_subject}. The setup "
            "and exe are Authenticode-signed with an RFC 3161 timestamp. Windows "
            "SmartScreen reputation builds over time, so a first download may still "
            "warn. Do not disable SmartScreen or other security settings; if it blocks "
            "the download or launch, stop."
        )
        windows_signing_limits = (
            f"Windows builds are Authenticode-signed by {publisher_subject}; macOS is "
            "ad hoc signed only (not notarized); Linux is unsigned. There are no "
            "auto-updates. Keep backups of your Work Time data."
        )
    return f"""# Work Time v{version} — install notes

These are pre-release alpha builds of Work Time for Windows, macOS and Linux.
Back up any existing Work Time data and quit older builds before testing a new one.

## Downloads

- Windows x64 setup (recommended): [{names["windows_setup"]}]({base}/{names["windows_setup"]}) — per-user installer for the current user, no administrator prompt. Installs Work Time with Start menu shortcuts and uninstalls cleanly while preserving app data. {windows_setup_signing}
- Windows x64 portable exe: [{names["windows_exe"]}]({base}/{names["windows_exe"]}) — single standalone console-free executable; run it directly, no installation. {windows_exe_signing}
- Windows notices: [{names["windows_licenses"]}]({base}/{names["windows_licenses"]}) — required notices for the standalone portable exe; extract beside it as `LICENSES\\`. The setup installs `LICENSES\\` beside the installed app.
- macOS 13+ Apple Silicon: [{names["macos_dmg"]}]({base}/{names["macos_dmg"]}) — open the DMG and drag Work Time to Applications. Ad hoc signed only and not notarized.
- Linux x64: [{names["linux_appimage"]}]({base}/{names["linux_appimage"]}) — Ubuntu 24.04 x86_64 (glibc 2.39); make executable and run. Notices are inside the AppImage under `usr/share/work-time-rune/LICENSES/`.
- Checksums: [{names["checksums"]}]({base}/{names["checksums"]}) — SHA-256 for every downloadable file except the checksum file itself.
{highlights_section}
## Verify first

- Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`
- macOS: `shasum -a 256 <file>`
- Windows (PowerShell): `Get-FileHash .\\<file> -Algorithm SHA256`

## Install

### Windows x64

1. {windows_verify_signing}
2. Back up `%APPDATA%\\dev.naufaldi.worktime` before running, and quit older Work Time builds. Work Time stores its profile database in `profiles\\local\\work-time.db` under that folder.
3. Recommended setup: run `{names["windows_setup"]}`. It installs for the current user under `%LOCALAPPDATA%\\Programs\\Work Time`, adds `Work Time` and `Uninstall Work Time` Start menu shortcuts, and upgrades an older per-user setup in place (same application id). Setup does not close a running Work Time, so quit it first: closing the window only hides it, so right-click the Work Time icon near the clock and choose **Quit**. It leaves `%APPDATA%\\dev.naufaldi.worktime` untouched; remove Work Time later from Windows Settings → Apps or the Start menu uninstall shortcut.
4. Portable exe: run `{names["windows_exe"]}` directly; it never installs anything or creates a Start menu entry. Extract `{names["windows_licenses"]}` beside it as `LICENSES\\` for the notices.
5. To test in isolation, set `WORK_TIME_DATA_DIR` to a fresh folder before launching. Delete `%APPDATA%\\dev.naufaldi.worktime` only if you intend to clear all local profiles, and only after a backup.

### macOS Apple Silicon (macOS 13 or newer)

1. Verify the SHA-256. The app is ad hoc signed only and not notarized, so Gatekeeper may block launch. Do not disable Gatekeeper or other security settings; if macOS blocks the app, stop.
2. Back up `~/Library/Application Support/dev.naufaldi.worktime` before running, and quit older Work Time builds.
3. Open `{names["macos_dmg"]}`, drag `Work Time` to the Applications folder, and open it from Applications. Notices are in `Work Time.app/Contents/Resources/LICENSES/` and in the DMG's `LICENSES` folder.

### Linux x64

1. Verify the SHA-256.
2. Back up `${{XDG_DATA_HOME:-$HOME/.local/share}}/dev.naufaldi.worktime` before running, and quit older builds.
3. Requirements: Ubuntu 24.04 x86_64 (glibc 2.39), X11 or Wayland, and the runtime libraries `libxkbcommon0`, `libwayland-client0`, `libxkbcommon-x11-0` (X11/Xvfb) and optionally `libvulkan1`:

   ```sh
   sudo apt install libxkbcommon0 libwayland-client0 libxkbcommon-x11-0 libvulkan1
   ```

4. Run:

   ```sh
   chmod +x {names["linux_appimage"]}
   ./{names["linux_appimage"]}
   ```

   If your system cannot run AppImages with FUSE, use `./{names["linux_appimage"]} --appimage-extract-and-run` or extract with `--appimage-extract`. Closing the window hides Work Time to the tray; use **Quit** in the tray menu to exit.

## Builds and limits

- Production account and sync settings are compiled in; no environment variables or launcher scripts are needed, and no staging settings are included. Work Time works locally and offline without signing in.
- Clerk sign-in and registration are configured in this build. The Account panel's last-synced time comes from confirmed server contact, was verified against the local test sync service and is stored per account, but the panel was not opened in a real Windows or macOS window, and live production registration, the Google registration/sign-in callback, token refresh after expiry, and authenticated task sync have not been verified end-to-end; treat sign-in and sync as unverified alpha functionality. Google Calendar is not configured in this build.
- AI limits are off until you enable each tool in Today. They read only what Codex, Claude Code and agy report locally, never credential files, keychains or cookies, and are never synced or exported. Packaged checks ran with stand-in tools and real signed-out tools showed signed out; live readings from signed-in provider accounts were not verified.
- Weekly activity is optional and local-only: it is stored in `work-time.activity.sqlite3` beside the local profile, is not synced, and is not included in exports. It is implemented for Windows, macOS and Linux X11; isolated live flows have been exercised on Linux X11 and a Windows standalone build, macOS activity tracking was not exercised live, and voluntary Windows lock/unlock behavior has not been exercised on a real profile. Weekly activity is unsupported on Wayland. The Windows bell's Do not disturb wording was verified on hosted runners, but loudness and Do not disturb playback have not been checked on a real profile.
- {windows_signing_limits}
"""


def sha256_file(path):
    digest = hashlib.sha256()
    with Path(path).open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _require_file(path, label):
    path = Path(path)
    if not path.is_file() or path.stat().st_size == 0:
        raise ValueError(f"Missing or empty {label}: {path}")
    return path


def _require_notices(directory):
    directory = Path(directory)
    if not directory.is_dir():
        raise ValueError(f"Missing notices directory: {directory}")
    files = [path for path in directory.rglob("*") if path.is_file()]
    if not files or any(path.stat().st_size == 0 for path in files):
        raise ValueError(f"Notices directory is empty or has empty files: {directory}")
    return directory


def _write_notices_zip(source, destination):
    destination.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(destination, "w", zipfile.ZIP_DEFLATED) as archive:
        for path in sorted(p for p in source.rglob("*") if p.is_file()):
            relative = Path("LICENSES") / path.relative_to(source)
            info = zipfile.ZipInfo(relative.as_posix(), date_time=(2020, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            archive.writestr(info, path.read_bytes())


def _require_receipt(receipt_path, label, **kwargs):
    if not receipt_path:
        raise ValueError(
            f"Windows signing is configured but the {label} signature receipt is missing"
        )
    return signing.read_receipt(receipt_path, **kwargs)


def assemble(
    version,
    output,
    *,
    linux_appimage,
    windows_setup,
    windows_exe,
    windows_licenses,
    macos_dmg,
    trust_path=None,
    windows_exe_receipt=None,
    windows_setup_receipt=None,
    windows_installed_receipt=None,
    windows_installed_sha256=None,
):
    names = asset_names(version)
    sources = {
        names["windows_setup"]: _require_file(windows_setup, "Windows setup"),
        names["windows_exe"]: _require_file(windows_exe, "Windows executable"),
        names["macos_dmg"]: _require_file(macos_dmg, "macOS DMG"),
        names["linux_appimage"]: _require_file(linux_appimage, "Linux AppImage"),
    }
    notices = _require_notices(windows_licenses)
    trust = signing.load_trust(trust_path)
    publisher_subject = None
    if trust["configured"]:
        if not windows_installed_sha256:
            raise ValueError(
                "Windows signing is configured but the installed app SHA-256 is missing"
            )
        portable = _require_receipt(
            windows_exe_receipt,
            "portable executable",
            artifact="portable",
            trust=trust,
            expected_sha256=sha256_file(sources[names["windows_exe"]]),
            version=version,
        )
        setup = _require_receipt(
            windows_setup_receipt,
            "setup",
            artifact="setup",
            trust=trust,
            expected_sha256=sha256_file(sources[names["windows_setup"]]),
            version=version,
        )
        installed = _require_receipt(
            windows_installed_receipt,
            "installed executable",
            artifact="installed",
            trust=trust,
            expected_sha256=windows_installed_sha256,
            version=version,
        )
        subjects = {
            portable["publisher_subject"],
            setup["publisher_subject"],
            installed["publisher_subject"],
        }
        if len(subjects) != 1:
            raise ValueError(
                "Windows signing receipts report different publishers within one release"
            )
        publisher_subject = setup["publisher_subject"]

    output = Path(output)
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    created = {}
    for name, source in sources.items():
        destination = output / name
        shutil.copyfile(source, destination)
        if name == names["linux_appimage"]:
            destination.chmod(0o755)
        created[name] = destination
    notices_zip = output / names["windows_licenses"]
    _write_notices_zip(notices, notices_zip)
    created[names["windows_licenses"]] = notices_zip
    notes = output / names["install_notes"]
    notes.write_text(install_notes(version, publisher_subject), encoding="utf-8")
    created[names["install_notes"]] = notes
    checksums = output / names["checksums"]
    lines = [f"{sha256_file(path)}  {name}" for name, path in created.items()]
    checksums.write_text("\n".join(lines) + "\n", encoding="utf-8")
    created[names["checksums"]] = checksums
    return created


def main():
    parser = argparse.ArgumentParser()
    subcommands = parser.add_subparsers(dest="command", required=True)
    assemble_command = subcommands.add_parser("assemble")
    assemble_command.add_argument("--version", required=True)
    assemble_command.add_argument("--output", required=True)
    assemble_command.add_argument("--linux-appimage", required=True)
    assemble_command.add_argument("--windows-setup", required=True)
    assemble_command.add_argument("--windows-exe", required=True)
    assemble_command.add_argument("--windows-licenses", required=True)
    assemble_command.add_argument("--macos-dmg", required=True)
    assemble_command.add_argument("--trust", default=None)
    assemble_command.add_argument("--windows-exe-receipt", default=None)
    assemble_command.add_argument("--windows-setup-receipt", default=None)
    assemble_command.add_argument("--windows-installed-receipt", default=None)
    assemble_command.add_argument("--windows-installed-sha256", default=None)
    args = parser.parse_args()
    created = assemble(
        args.version,
        args.output,
        linux_appimage=args.linux_appimage,
        windows_setup=args.windows_setup,
        windows_exe=args.windows_exe,
        windows_licenses=args.windows_licenses,
        macos_dmg=args.macos_dmg,
        trust_path=args.trust,
        windows_exe_receipt=args.windows_exe_receipt,
        windows_setup_receipt=args.windows_setup_receipt,
        windows_installed_receipt=args.windows_installed_receipt,
        windows_installed_sha256=args.windows_installed_sha256,
    )
    for name in sorted(created):
        print(name)


if __name__ == "__main__":
    main()
