import hashlib
import os
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

import linux
import macos_dmg
import release

VERSION = "0.1.0-alpha.6"
HIGHLIGHTS = [
    "Tidy up on Today deletes one or several to-dos at once, open or done. Focus time already recorded for them stays in History.",
    "Leaving Tidy up by keyboard keeps the focused control in view, and quick-add prompts are easier to read.",
    "The account control stays visible as the window narrows.",
    "On a Mac, the header leaves room for the close, minimize and zoom buttons. In narrow windows, the water reminder no longer covers the header.",
    "Windows setup asks you to quit Work Time from the tray before it replaces anything, so an upgrade no longer stops with a DeleteFile error.",
    "Windows setup offers two separate choices when it finishes: open Work Time now, and start it when you sign in to Windows (off by default).",
    "Copies installed by the Windows setup read GitHub's public release list at launch and about every 12 hours, and show when a newer version is out. This build opens the release page; it never installs an update itself. Portable, macOS and Linux copies do not check.",
    "The timer and sync do less work, most noticeably with a long history. Existing profiles are upgraded the first time this build opens them, so back up first.",
]
ALPHA5_HIGHLIGHTS = [
    "Activity is a main tab beside History, with clearer off, empty and paused states, week navigation that still reaches saved weeks while tracking is off, and a scrollable weekly ledger.",
    "Today can show optional AI usage limits reported by Codex, Claude Code and agy, off until enabled for each tool; readings appear only while current and never count as focus. Claude Code shares limits only after you add its status-line command.",
    'The Account panel shows "Last synced 30 min ago" from confirmed server contact (or "No sync confirmed yet"), keeps it per account across restarts, and states the automatic sync timing.',
    "Water reminder previews use the local calendar so the next reminder time stays correct across daylight-saving changes.",
    "The notification bell says when Windows Do not disturb is silencing alerts, notifications and Calendar recheck when the window regains focus, and enabled Codex limits recheck on return (at most every 10 minutes).",
    "Windows sign-in completes the local callback before closing the browser connection, so the browser returns without a connection reset.",
]
ALPHA4_FIXES = [
    "Space pauses and resumes focus without opening Sign in.",
    "Today shows positive sub-minute effort and partial credit for very short focus.",
    "The Today `T` keycap appears only on Scene, where `T` works.",
    "`Finish now (partial)` stops a running or paused focus from Scene and keeps the time actually worked.",
    'Today says "Nothing left open" when every to-do is done and keeps completed work visible.',
    "History's empty state names focus instead of drinks.",
    "Compact navigation keeps the live timer visible across tabs, including while paused.",
]


class ReleaseAssets(unittest.TestCase):
    def _empty_trust(self, root: Path) -> Path:
        path = root / "empty-trust.json"
        path.write_text('{"publishers": []}', encoding="utf-8")
        return path

    def _inputs(self, root: Path):
        root.mkdir(parents=True, exist_ok=True)
        setup = root / f"WorkTime-{VERSION}-windows-x64-setup.exe"
        exe = root / "work-time.exe"
        appimage = root / "work-time-linux-x64.AppImage"
        dmg = root / "work-time-macos-arm64.dmg"
        headers = root / "work-time-windows-x86_64" / "LICENSES"
        setup.write_bytes(b"MZ-windows-setup")
        exe.write_bytes(b"MZ-windows-standalone")
        appimage.write_bytes(b"\x7fELF-appimage")
        dmg.write_bytes(b"UDZO-dmg")
        (headers / "THIRD-PARTY-LICENSES" / "ring-0.17.14").mkdir(parents=True)
        (headers / "LICENSE").write_text("Apache License 2.0\n")
        (headers / "THIRD-PARTY-NOTICES.md").write_text("- crate\n")
        (headers / "THIRD-PARTY-LICENSES" / "ring-0.17.14" / "LICENSE").write_text(
            "ring license\n"
        )
        return {
            "linux_appimage": appimage,
            "windows_setup": setup,
            "windows_exe": exe,
            "windows_licenses": headers,
            "macos_dmg": dmg,
        }

    def test_asset_names_are_versioned_and_release_version_is_validated(self):
        self.assertEqual(
            release.asset_names(VERSION),
            {
                "windows_setup": f"WorkTime-{VERSION}-windows-x64-setup.exe",
                "windows_exe": f"WorkTime-{VERSION}-windows-x64.exe",
                "windows_licenses": f"WorkTime-{VERSION}-windows-x64-LICENSES.zip",
                "macos_dmg": f"WorkTime-{VERSION}-macos-arm64.dmg",
                "linux_appimage": f"WorkTime-{VERSION}-linux-x64.AppImage",
                "install_notes": "INSTALL.md",
                "checksums": "SHA256SUMS.txt",
            },
        )
        for valid in ["0.1.0", VERSION, "1.2.3-rc.1"]:
            with self.subTest(valid=valid):
                release.validate_version(valid)
        for invalid in [
            "",
            "v0.1.0-alpha.3",
            "0.1",
            "0.1.0-",
            "0.1.0-alpha/3",
            "1.2.3\n",
        ]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                release.validate_version(invalid)

    def test_assemble_names_assets_zips_notices_and_writes_checksums_and_notes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = self._inputs(root / "in")
            trust = self._empty_trust(root)
            first = release.assemble(
                VERSION, root / "out1", trust_path=trust, **inputs
            )
            second = release.assemble(
                VERSION, root / "out2", trust_path=trust, **inputs
            )
            names = release.asset_names(VERSION)
            expected_hashes = {
                names["windows_setup"]: hashlib.sha256(b"MZ-windows-setup").hexdigest(),
                names["windows_exe"]: hashlib.sha256(
                    b"MZ-windows-standalone"
                ).hexdigest(),
                names["macos_dmg"]: hashlib.sha256(b"UDZO-dmg").hexdigest(),
                names["linux_appimage"]: hashlib.sha256(
                    b"\x7fELF-appimage"
                ).hexdigest(),
            }
            for name in names.values():
                self.assertTrue((root / "out1" / name).is_file(), name)
                self.assertEqual(
                    first[name].read_bytes(), second[name].read_bytes(), name
                )

            for name, digest in expected_hashes.items():
                self.assertEqual(
                    hashlib.sha256((root / "out1" / name).read_bytes()).hexdigest(),
                    digest,
                )
            checksum_lines = (root / "out1" / "SHA256SUMS.txt").read_text().splitlines()
            parsed = {
                line.split("  ", 1)[1]: line.split("  ", 1)[0]
                for line in checksum_lines
            }
            self.assertEqual(
                set(parsed),
                {
                    names["windows_setup"],
                    names["windows_exe"],
                    names["windows_licenses"],
                    names["macos_dmg"],
                    names["linux_appimage"],
                    names["install_notes"],
                },
            )
            for name, digest in parsed.items():
                self.assertEqual(
                    digest,
                    hashlib.sha256((root / "out1" / name).read_bytes()).hexdigest(),
                    name,
                )

            notices_zip = root / "out1" / names["windows_licenses"]
            with zipfile.ZipFile(notices_zip) as archive:
                self.assertEqual(
                    sorted(archive.namelist()),
                    [
                        "LICENSES/LICENSE",
                        "LICENSES/THIRD-PARTY-LICENSES/ring-0.17.14/LICENSE",
                        "LICENSES/THIRD-PARTY-NOTICES.md",
                    ],
                )
                self.assertEqual(
                    archive.read("LICENSES/THIRD-PARTY-LICENSES/ring-0.17.14/LICENSE"),
                    b"ring license\n",
                )

            notes = (root / "out1" / "INSTALL.md").read_text()
            base = f"https://github.com/naufaldi/work-time-apps/releases/download/v{VERSION}/"
            for name in expected_hashes:
                self.assertIn(base + name, notes)
            for required in [
                "Windows x64 setup (recommended)",
                "Windows x64 portable exe",
                "unsigned",
                "ad hoc signed only",
                "not notarized",
                "Applications",
                "AppImage",
                "Ubuntu 24.04",
                "libxkbcommon0",
                "libwayland-client0",
                "libxkbcommon-x11-0",
                "Wayland",
                "sha256sum -c SHA256SUMS.txt",
                "Get-FileHash",
                "dev.naufaldi.worktime",
                "works locally and offline without signing in",
                "Google registration/sign-in callback",
                "token refresh after expiry",
                "authenticated task sync",
                "not been verified end-to-end",
                "Weekly activity is optional and local-only",
                "work-time.activity.sqlite3",
                "unsupported on Wayland",
            ]:
                self.assertIn(required, notes)
            for fix in HIGHLIGHTS:
                self.assertIn(fix, notes)
            for required in [
                "verified against the local test sync service",
                "not opened in a real Windows or macOS window",
                "live production registration",
                "not been exercised on a real profile",
                "macOS activity tracking was not exercised live",
                "signed-out tools showed signed out",
                "Nothing installs updates by itself",
            ]:
                self.assertIn(required, notes)

    def test_install_notes_keep_alpha_4_fixes_for_that_version_and_omit_other_highlights(
        self,
    ):
        alpha4 = release.install_notes("0.1.0-alpha.4")
        self.assertIn("The seven audit fixes in this build:", alpha4)
        for fix in ALPHA4_FIXES:
            self.assertIn(fix, alpha4)
        for highlight in HIGHLIGHTS + ALPHA5_HIGHLIGHTS:
            self.assertNotIn(highlight, alpha4)
        alpha5 = release.install_notes("0.1.0-alpha.5")
        self.assertIn("Highlights in this alpha build:", alpha5)
        self.assertNotIn("The seven audit fixes in this build:", alpha5)
        for older in (alpha4, alpha5):
            self.assertIn("There are no auto-updates.", older)
            self.assertNotIn("Nothing installs updates by itself", older)
        for highlight in ALPHA5_HIGHLIGHTS:
            self.assertIn(highlight, alpha5)
        for highlight in HIGHLIGHTS:
            self.assertNotIn(highlight, alpha5)
        alpha6 = release.install_notes(VERSION)
        self.assertIn("Highlights in this alpha build:", alpha6)
        self.assertNotIn("The seven audit fixes in this build:", alpha6)
        for highlight in ALPHA5_HIGHLIGHTS:
            self.assertNotIn(highlight, alpha6)
        other = release.install_notes("1.2.3-rc.1")
        self.assertNotIn("What's new in this alpha", other)
        for highlight in HIGHLIGHTS + ALPHA5_HIGHLIGHTS:
            self.assertNotIn(highlight, other)
        self.assertIn("Windows x64 setup (recommended)", other)

    def test_assemble_rejects_missing_or_empty_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = self._inputs(root / "in")
            trust = self._empty_trust(root)
            with self.assertRaises(ValueError):
                release.assemble("../bad", root / "out", trust_path=trust, **inputs)
            missing = {**inputs, "macos_dmg": root / "in" / "missing.dmg"}
            with self.assertRaises(ValueError):
                release.assemble(VERSION, root / "out", trust_path=trust, **missing)
            empty = {**inputs, "linux_appimage": root / "in" / "empty"}
            Path(empty["linux_appimage"]).write_bytes(b"")
            with self.assertRaises(ValueError):
                release.assemble(VERSION, root / "out", trust_path=trust, **empty)
            missing_setup = {
                **inputs,
                "windows_setup": root / "in" / "missing-setup.exe",
            }
            with self.assertRaises(ValueError):
                release.assemble(
                    VERSION, root / "out", trust_path=trust, **missing_setup
                )
            empty_licenses = root / "empty-licenses"
            empty_licenses.mkdir()
            with self.assertRaises(ValueError):
                release.assemble(
                    VERSION,
                    root / "out",
                    trust_path=trust,
                    **{**inputs, "windows_licenses": empty_licenses},
                )


class RunePackageWorkflow(unittest.TestCase):
    WORKFLOW = (
        Path(__file__).resolve().parents[2] / ".github/workflows/rune-package.yml"
    ).read_text(encoding="utf-8")

    def test_one_parallel_workflow_builds_and_assembles_the_windows_setup(self):
        workflow = self.WORKFLOW
        self.assertIn('      - "packaging/windows-setup/**"', workflow)
        self.assertIn("default: 0.1.0-alpha.6", workflow)
        setup_job = workflow.split("  windows-x64-setup:\n", 1)
        self.assertEqual(len(setup_job), 2, "missing windows-x64-setup job")
        setup_body = setup_job[1].split("\n  macos-arm64:\n", 1)[0]
        self.assertIn("runs-on: windows-latest", setup_body)
        self.assertIn("./packaging/windows-setup/build.ps1", setup_body)
        self.assertIn("./packaging/windows-setup/test-install.ps1", setup_body)
        self.assertIn("REQUIRE_GUI: ${{ inputs.production && '1' || '0' }}", setup_body)
        self.assertIn(
            "rune-windows-x64-setup-${{ inputs.production && 'production' || 'test' }}",
            setup_body,
        )
        self.assertIn(
            "RELEASE_VERSION: ${{ inputs.release_version || '0.1.0-alpha.6' }}",
            setup_body,
        )
        self.assertIn(
            "RELEASE_VERSION: ${{ steps.signing.outputs.release_version }}",
            setup_body,
        )
        self.assertIn(
            "python packaging/rune/build.py ${{ inputs.production && '--production' || '' }} --release-version \"$RELEASE_VERSION\"",
            setup_body,
        )
        release_job = workflow.split("  release-assets:\n", 1)[1]
        self.assertRegex(release_job, r"needs:\s*\[[^\]]*windows-x64-setup[^\]]*\]")
        self.assertIn("name: rune-windows-x64-setup-production", release_job)
        self.assertIn("--windows-setup", release_job)
        self.assertIn("setup_exe_sha256", release_job)
        self.assertIn("--verify-windows-exe", release_job)
        self.assertIn("python3 packaging/rune/release.py assemble", release_job)

    def test_macos_package_must_open_and_upgrade_a_profile_before_upload(self):
        body = self.WORKFLOW.split("\n  macos-arm64:\n", 1)[1]
        body = body.split("\n  release-assets:\n", 1)[0]
        smoke = body.index("packaging/rune/macos-smoke.sh")
        self.assertLess(body.index("Verify mounted drag-to-Applications DMG"), smoke)
        self.assertLess(smoke, body.index("- name: Upload macOS package"))


class MacOsDmg(unittest.TestCase):
    def test_stage_volume_moves_signed_app_adds_applications_link_and_copies_notices(
        self,
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            app = root / "Work Time.app"
            licenses = app / "Contents" / "Resources" / "LICENSES"
            licenses.mkdir(parents=True)
            (app / "Contents" / "MacOS").mkdir()
            (app / "Contents" / "MacOS" / "work-time").write_bytes(b"mach-o")
            (licenses / "LICENSE").write_text("Apache License 2.0\n")
            staging = root / "stage"
            macos_dmg.stage_volume(app, staging)
            self.assertFalse(app.exists())
            self.assertTrue(
                (
                    staging / "Work Time.app" / "Contents" / "MacOS" / "work-time"
                ).is_file()
            )
            link = staging / "Applications"
            self.assertTrue(link.is_symlink())
            self.assertEqual(os.readlink(link), "/Applications")
            self.assertEqual(
                (staging / "LICENSES" / "LICENSE").read_text(), "Apache License 2.0\n"
            )
            install = (staging / "INSTALL.txt").read_text()
            self.assertIn("Drag Work Time to the Applications folder", install)
            self.assertIn("ad hoc signed and not notarized", install)
            self.assertLess(install.index("Back up"), install.index("Drag Work Time"))
            self.assertLess(
                install.index("Drag Work Time"), install.index("Open Work Time")
            )

    def test_stage_volume_requires_app_notices_before_moving_the_app(self):
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "Work Time.app"
            (app / "Contents" / "MacOS").mkdir(parents=True)
            with self.assertRaises(ValueError):
                macos_dmg.stage_volume(app, Path(tmp) / "stage")
            self.assertTrue(app.is_dir())

    def test_dmg_create_command_is_compressed_udzo_with_volume_and_staging_folder(self):
        self.assertEqual(
            macos_dmg.create_dmg_command(
                Path("/tmp/stage"), Path("/tmp/work-time.dmg")
            ),
            [
                "hdiutil",
                "create",
                "-volname",
                "Work Time",
                "-srcfolder",
                "/tmp/stage",
                "-ov",
                "-format",
                "UDZO",
                "/tmp/work-time.dmg",
            ],
        )


class LinuxNotices(unittest.TestCase):
    def test_stage_licenses_copies_work_time_texts_and_collects_dependency_notices(
        self,
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "LICENSE": "Apache License 2.0\n",
                "rune/ui/assets/fonts/OFL.txt": "SIL OPEN FONT LICENSE\n",
                "packaging/rune/Rune-LICENSE.txt": "MIT Rune\n",
                "packaging/rune/Rune-THIRD_PARTY_NOTICES.md": "Rune notices\n",
            }
            for rel, content in files.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content)

            def fake_notices(destination):
                (destination / "THIRD-PARTY-NOTICES.md").write_text("- crate\n")
                nested = destination / "THIRD-PARTY-LICENSES" / "ring"
                nested.mkdir(parents=True)
                (nested / "LICENSE").write_text("ring license\n")

            previous = os.getcwd()
            try:
                os.chdir(root)
                with mock.patch.object(linux, "notices", fake_notices):
                    staged = linux.stage_licenses(root / "out")
            finally:
                os.chdir(previous)
            self.assertEqual(staged, root / "out" / "LICENSES")
            self.assertEqual((staged / "LICENSE").read_text(), files["LICENSE"])
            self.assertEqual(
                (staged / "FONT-LICENSES.txt").read_text(),
                files["rune/ui/assets/fonts/OFL.txt"],
            )
            self.assertEqual(
                (staged / "RUNE-LICENSE.txt").read_text(),
                files["packaging/rune/Rune-LICENSE.txt"],
            )
            self.assertEqual(
                (staged / "RUNE-THIRD-PARTY-NOTICES.md").read_text(),
                files["packaging/rune/Rune-THIRD_PARTY_NOTICES.md"],
            )
            self.assertEqual(
                (staged / "THIRD-PARTY-NOTICES.md").read_text(), "- crate\n"
            )
            self.assertEqual(
                (staged / "THIRD-PARTY-LICENSES" / "ring" / "LICENSE").read_text(),
                "ring license\n",
            )
