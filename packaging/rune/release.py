import argparse
import hashlib
import re
import shutil
import zipfile
from pathlib import Path

REPOSITORY = "naufaldi/work-time-apps"
VERSION_PATTERN = re.compile(
    r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
    r"(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$"
)


def validate_version(version):
    if not VERSION_PATTERN.fullmatch(version) or version.startswith("v"):
        raise ValueError(f"Invalid release version: {version!r}")
    return version


def asset_names(version):
    version = validate_version(version)
    return {
        "windows_exe": f"WorkTime-{version}-windows-x64.exe",
        "windows_licenses": f"WorkTime-{version}-windows-x64-LICENSES.zip",
        "macos_dmg": f"WorkTime-{version}-macos-arm64.dmg",
        "linux_appimage": f"WorkTime-{version}-linux-x64.AppImage",
        "install_notes": "INSTALL.md",
        "checksums": "SHA256SUMS.txt",
    }


def install_notes(version):
    names = asset_names(version)
    base = f"https://github.com/{REPOSITORY}/releases/download/v{version}"
    return f"""# Work Time v{version} — install notes

These are pre-release alpha builds of Work Time, one direct download per desktop platform.
Back up any existing Work Time data and quit older builds before testing a new one.

## Downloads

- Windows x64: [{names["windows_exe"]}]({base}/{names["windows_exe"]}) — single standalone executable. Not code-signed.
- Windows notices: [{names["windows_licenses"]}]({base}/{names["windows_licenses"]}) — required notices for the standalone exe; extract beside it as `LICENSES\\`.
- macOS 13+ Apple Silicon: [{names["macos_dmg"]}]({base}/{names["macos_dmg"]}) — open the DMG and drag Work Time to Applications. Ad hoc signed only and not notarized.
- Linux x64: [{names["linux_appimage"]}]({base}/{names["linux_appimage"]}) — make executable and run. Notices are inside the AppImage under `usr/share/work-time-rune/LICENSES/`.
- Checksums: [{names["checksums"]}]({base}/{names["checksums"]}).

## Verify first

- Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`
- macOS: `shasum -a 256 <file>`
- Windows (PowerShell): `Get-FileHash .\\<file> -Algorithm SHA256`

## Install

### Windows x64

1. Verify the SHA-256. The exe is unsigned, so Windows SmartScreen may warn. Do not disable SmartScreen or other security settings; if it blocks the download or launch, stop.
2. Back up `%APPDATA%\\dev.naufaldi.worktime` before running, and quit older Work Time builds. Work Time stores its profile database in `profiles\\local\\work-time.db` under that folder.
3. Run `{names["windows_exe"]}` directly. Extract `{names["windows_licenses"]}` beside it as `LICENSES\\` if you want the notices next to the exe.

### macOS Apple Silicon (macOS 13 or newer)

1. Verify the SHA-256. The app is ad hoc signed only and not notarized, so Gatekeeper may block launch. Do not disable Gatekeeper or other security settings; if macOS blocks the app, stop.
2. Back up `~/Library/Application Support/dev.naufaldi.worktime` before running, and quit older Work Time builds.
3. Open `{names["macos_dmg"]}`, drag `Work Time` to the Applications folder, and open it from Applications. Notices are in `Work Time.app/Contents/Resources/LICENSES/` and in the DMG's `LICENSES` folder.

### Linux x64

1. Verify the SHA-256.
2. Back up `${{XDG_DATA_HOME:-$HOME/.local/share}}/dev.naufaldi.worktime` before running, and quit older builds.
3. Run:

   ```sh
   chmod +x {names["linux_appimage"]}
   ./{names["linux_appimage"]}
   ```

   If your system cannot run AppImages with FUSE, use `./{names["linux_appimage"]} --appimage-extract-and-run` or extract with `--appimage-extract`. Runtime libraries: `libxkbcommon0`, `libwayland-client0`, and `libxkbcommon-x11-0` under X11/Xvfb.

## Builds and limits

- Production account and sync settings are compiled in; no environment variables or launcher scripts are needed, and no staging settings are included. Work Time works locally without signing in.
- Live Google registration/sign-in callback, token refresh and authenticated sync are not proven end-to-end; treat account and sync behavior as unverified alpha functionality.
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


def assemble(
    version,
    output,
    *,
    linux_appimage,
    windows_exe,
    windows_licenses,
    macos_dmg,
):
    names = asset_names(version)
    output = Path(output)
    if output.exists():
        shutil.rmtree(output)
    output.mkdir(parents=True)
    sources = {
        names["windows_exe"]: _require_file(windows_exe, "Windows executable"),
        names["macos_dmg"]: _require_file(macos_dmg, "macOS DMG"),
        names["linux_appimage"]: _require_file(linux_appimage, "Linux AppImage"),
    }
    notices = _require_notices(windows_licenses)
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
    notes.write_text(install_notes(version))
    created[names["install_notes"]] = notes
    checksums = output / names["checksums"]
    lines = [f"{sha256_file(path)}  {name}" for name, path in created.items()]
    checksums.write_text("\n".join(lines) + "\n")
    created[names["checksums"]] = checksums
    return created


def main():
    parser = argparse.ArgumentParser()
    subcommands = parser.add_subparsers(dest="command", required=True)
    assemble_command = subcommands.add_parser("assemble")
    assemble_command.add_argument("--version", required=True)
    assemble_command.add_argument("--output", required=True)
    assemble_command.add_argument("--linux-appimage", required=True)
    assemble_command.add_argument("--windows-exe", required=True)
    assemble_command.add_argument("--windows-licenses", required=True)
    assemble_command.add_argument("--macos-dmg", required=True)
    args = parser.parse_args()
    created = assemble(
        args.version,
        args.output,
        linux_appimage=args.linux_appimage,
        windows_exe=args.windows_exe,
        windows_licenses=args.windows_licenses,
        macos_dmg=args.macos_dmg,
    )
    for name in sorted(created):
        print(name)


if __name__ == "__main__":
    main()
