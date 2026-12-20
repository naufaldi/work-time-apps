import argparse
import os
import shutil
import subprocess
from pathlib import Path

INSTALL_TEXT = """Work Time

1. Quit any older Work Time builds. Back up any existing Work Time data in
   ~/Library/Application Support/dev.naufaldi.worktime before opening this alpha build.
2. Drag Work Time to the Applications folder.
3. Open Work Time from Applications.

This alpha build is ad hoc signed and not notarized. If macOS blocks it, do not disable
Gatekeeper or other security settings; stop and report the warning.
"""


def stage_volume(app, staging):
    app = Path(app)
    staging = Path(staging)
    licenses = app / "Contents" / "Resources" / "LICENSES"
    if not app.is_dir() or not licenses.is_dir():
        raise ValueError(f"Missing app bundle or notices: {app}")
    if staging.exists():
        shutil.rmtree(staging)
    staging.mkdir(parents=True)
    staged_app = staging / app.name
    shutil.move(str(app), str(staged_app))
    os.symlink("/Applications", staging / "Applications")
    shutil.copytree(
        staged_app / "Contents" / "Resources" / "LICENSES", staging / "LICENSES"
    )
    (staging / "INSTALL.txt").write_text(INSTALL_TEXT)
    return staging


def create_dmg_command(staging, output, volume_name="Work Time"):
    return [
        "hdiutil",
        "create",
        "-volname",
        volume_name,
        "-srcfolder",
        str(staging),
        "-ov",
        "-format",
        "UDZO",
        str(output),
    ]


def build_dmg(staging, output, volume_name="Work Time"):
    output = Path(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        create_dmg_command(staging, output, volume_name=volume_name), check=True
    )
    subprocess.run(["hdiutil", "verify", str(output)], check=True)
    return output


def main():
    parser = argparse.ArgumentParser()
    subcommands = parser.add_subparsers(dest="command", required=True)
    stage = subcommands.add_parser("stage")
    stage.add_argument("--app", required=True)
    stage.add_argument("--staging", required=True)
    build = subcommands.add_parser("build")
    build.add_argument("--staging", required=True)
    build.add_argument("--output", required=True)
    build.add_argument("--volume", default="Work Time")
    args = parser.parse_args()
    if args.command == "stage":
        stage_volume(args.app, args.staging)
    else:
        build_dmg(args.staging, args.output, volume_name=args.volume)


if __name__ == "__main__":
    main()
