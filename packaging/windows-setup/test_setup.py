import re
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
ISS = (HERE / "work-time-setup.iss").read_text(encoding="utf-8")
BUILD = (HERE / "build.ps1").read_text(encoding="utf-8")
TEST = (HERE / "test-install.ps1").read_text(encoding="utf-8")
WORKFLOW = (REPO / ".github/workflows/rune-windows-setup.yml").read_text(
    encoding="utf-8"
)
PACKAGE = (REPO / ".github/workflows/rune-package.yml").read_text(encoding="utf-8")
PRIVATE_HANDOFF_STEPS = {
    "Refuse unsupported SignPath provider in private handoff",
    "Verify private handoff encryption roundtrip",
    "Encrypt production setup for private handoff",
    "Upload setup evidence",
    "Upload Windows test setup package",
    "Upload encrypted production setup handoff",
}


def setup_steps(workflow):
    job = workflow.split("\n  windows-x64-setup:\n", 1)[1]
    job = re.split(r"(?m)^  \S", job, maxsplit=1)[0]
    steps = {}
    for step in re.split(r"(?m)^      - name: ", job)[1:]:
        name, _, body = step.partition("\n")
        steps[name.strip()] = body.strip()
    return steps


def section(name):
    match = re.search(
        rf"(?ms)^\[{re.escape(name)}\]\s*\n(.*?)(?=^\[|\Z)", ISS
    )
    return match.group(1) if match else ""


PROSE_ONLY_PATHS = (
    "packaging/rune/README.md",
    "packaging/windows-setup/README.md",
    "rune/CONTRACTS.md",
    "rune/README.md",
    "rune/core/README.md",
    "rune/foreground/README.md",
    "rune/src/shell/README.md",
    "rune/ui/README.md",
    "rune/ui/assets/fonts/README.md",
)
PACKAGING_INPUT_PATHS = (
    "LICENSE",
    "packaging/rune/Rune-LICENSE.txt",
    "packaging/rune/Rune-THIRD_PARTY_NOTICES.md",
    "packaging/rune/notices/macos-arm64/THIRD-PARTY-LICENSES/README.md",
    "packaging/rune/notices/windows-x64/THIRD-PARTY-NOTICES.md",
    "rune/ui/assets/fonts/OFL.txt",
)


def workflow_paths(section_name):
    lines = PACKAGE.splitlines()
    paths = []
    for line in lines[lines.index(f"  {section_name}:") + 1 :]:
        if line.startswith("  ") and not line.startswith("    "):
            break
        match = re.fullmatch(r'      - "([^"]+)"', line)
        if match:
            paths.append(match.group(1))
    return paths


def path_filter_triggers(patterns, changed_paths):
    regexes = []
    for pattern in patterns:
        exclude = pattern.startswith("!")
        body = pattern[1:] if exclude else pattern
        regex = re.escape(body).replace(r"\*\*", ".*").replace(r"\*", "[^/]*")
        regexes.append((exclude, re.compile(regex + r"\Z")))
    included = [False] * len(changed_paths)
    for exclude, regex in regexes:
        for index, path in enumerate(changed_paths):
            if regex.match(path):
                included[index] = not exclude
    return any(included)


class SetupScript(unittest.TestCase):
    def test_installer_is_per_user_and_never_requests_admin(self):
        self.assertRegex(ISS, r"(?m)^PrivilegesRequired=lowest\s*$")
        override = re.search(
            r"(?m)^PrivilegesRequiredOverridesAllowed=(.*)$", ISS
        )
        self.assertIsNotNone(override)
        self.assertEqual(override.group(1).strip(), "")
        self.assertIn("DefaultDirName={localappdata}\\Programs\\Work Time", ISS)
        self.assertIn("DefaultGroupName=Work Time", ISS)
        self.assertIn("ArchitecturesAllowed=x64compatible", ISS)
        for forbidden in (
            "PrivilegesRequired=admin",
            "PrivilegesRequired=highest",
            "{commonprograms}",
            "{commonstartmenu}",
            "{autopf}",
            "{commonappdata}",
            "{commonfiles}",
        ):
            self.assertNotIn(forbidden.lower(), ISS.lower())

    def test_signed_setup_names_its_product_version_and_file_for_the_updater(self):
        setup = section("Setup")
        for line in (
            "VersionInfoProductName=Work Time",
            "VersionInfoProductTextVersion={#AppVersion}",
            "VersionInfoOriginalFileName={#OutputBaseFilename}.exe",
        ):
            self.assertIn(line, setup.splitlines())

    def test_setup_creates_stable_shortcut_notices_and_uninstall(self):
        icons = section("Icons")
        self.assertRegex(
            icons,
            r'Name:\s*"\{group\}\\Work Time";\s*Filename:\s*"\{app\}\\work-time\.exe";\s*'
            r'WorkingDir:\s*"\{app\}";\s*IconFilename:\s*"\{app\}\\work-time\.exe"',
        )
        self.assertRegex(
            icons,
            r'Name:\s*"\{group\}\\Uninstall Work Time";\s*Filename:\s*"\{uninstallexe\}"',
        )
        self.assertIn("UninstallDisplayName=Work Time", ISS)
        self.assertIn("UninstallDisplayIcon={app}\\work-time.exe", ISS)
        files = section("Files")
        self.assertRegex(
            files,
            r'Source:\s*"\{#SourceExe\}";\s*DestDir:\s*"\{app\}";\s*'
            r'DestName:\s*"work-time\.exe"',
        )
        for notice in (
            "LICENSE",
            "FONT-LICENSES.txt",
            "RUNE-LICENSE.txt",
            "RUNE-THIRD-PARTY-NOTICES.md",
            "THIRD-PARTY-NOTICES.md",
            "THIRD-PARTY-LICENSES",
        ):
            self.assertIn(notice, files)

    def test_installer_does_not_auto_install_delete_app_data_or_write_machine_state(self):
        self.assertEqual(section("Registry"), "")
        self.assertEqual(section("Run"), "")
        self.assertEqual(section("UninstallDelete"), "")
        for forbidden in (
            "{userappdata}",
            "{appdata}",
            "{localappdata}",
        ):
            for line in ISS.splitlines():
                if line.strip().startswith("DefaultDirName="):
                    continue
                self.assertNotIn(forbidden, line)
        self.assertNotIn("ChangesAssociations=yes", ISS)
        self.assertNotIn("ChangesEnvironment=yes", ISS)
        self.assertIn("CloseApplications=no", ISS)
        self.assertIn("RestartApplications=no", ISS)

    def test_finish_actions_are_interactive_and_current_user_only(self):
        code = section("Code")
        self.assertIn("Open Work Time now", code)
        self.assertIn("Start Work Time when I sign in to Windows", code)
        self.assertIn("{userstartup}", code)
        self.assertNotIn("{commonstartup}", code)
        self.assertNotIn("HKLM", code)
        self.assertRegex(code, r"(?i)if \(CurPageID <> wpFinished\) or WizardSilent then")
        self.assertEqual(code.count("Exec("), 1)

    def test_isolated_override_pages_are_enabled_for_windows_test(self):
        self.assertIn("DisableDirPage=no", ISS)
        self.assertIn("DisableProgramGroupPage=no", ISS)


class SetupWorkflow(unittest.TestCase):
    def test_workflow_is_isolated_read_only_and_never_publishes(self):
        self.assertRegex(WORKFLOW, r"(?m)^permissions:\s*\n\s+contents:\s*read\s*$")
        self.assertNotIn("contents: write", WORKFLOW)
        for forbidden in (
            "gh release",
            "release create",
            "action-gh-release",
            "upload-release",
            "workflow_call",
            "rune-package.yml",
        ):
            self.assertNotIn(forbidden, WORKFLOW)
        self.assertIn(
            "actions/checkout@fbc6f3992d24b796d5a048ff273f7fcc4a7b6c09", WORKFLOW
        )
        self.assertIn("persist-credentials: false", WORKFLOW)

    def test_production_settings_match_the_reviewed_values(self):
        expected = {
            "WORK_TIME_CLERK_ISSUER": "https://clerk.worktime.naufaldi.com",
            "WORK_TIME_CLERK_CLIENT_ID": "nBtxlJOyDJf1kzsM",
            "WORK_TIME_CLERK_SIGN_UP_URL": "https://accounts.worktime.naufaldi.com/sign-up",
            "WORK_TIME_SYNC_URL": "https://work-time-sync-production.naufaldi-rafif.workers.dev",
        }
        for key, value in expected.items():
            pattern = (
                rf"(?m)^\s+{key}:\s*\$\{{\{{\s*inputs\.production\s*&&\s*"
                rf"'{re.escape(value)}'\s*\|\|\s*''\s*\}}\}}\s*$"
            )
            self.assertRegex(WORKFLOW, pattern)
        self.assertIn(
            "RELEASE_VERSION: ${{ inputs.release_version || '0.1.0-alpha.3' }}",
            WORKFLOW,
        )
        self.assertIn(
            "RELEASE_VERSION: ${{ steps.signing.outputs.release_version }}",
            WORKFLOW,
        )
        self.assertIn(
            "python packaging/rune/build.py ${{ inputs.production && '--production' || '' }} --release-version \"$RELEASE_VERSION\"",
            WORKFLOW,
        )
        self.assertNotIn('--release-version "${{ inputs.release_version', WORKFLOW)

    def test_production_requires_the_console_free_build(self):
        self.assertIn(
            "REQUIRE_GUI: ${{ inputs.production && '1' || '0' }}", WORKFLOW
        )
        self.assertIn("RequireGuiSubsystem", BUILD)
        self.assertIn("console-free Windows GUI executable (PE subsystem 2)", BUILD)
        self.assertIn("if ($RequireGuiSubsystem -and $subsystem -ne 2)", BUILD)
        self.assertIn("[switch]$RequireGuiSubsystem", TEST)
        self.assertIn("Assert-Equal $portableSubsystem 2", TEST)

    def test_workflow_builds_and_runs_the_isolated_windows_test(self):
        self.assertIn("runs-on: windows-latest", WORKFLOW)
        self.assertIn("./packaging/windows-setup/build.ps1", WORKFLOW)
        self.assertIn("./packaging/windows-setup/test-install.ps1", WORKFLOW)
        self.assertIn("python -B -m unittest discover -s packaging/windows-setup", WORKFLOW)

    def test_production_binary_is_never_uploaded_in_plaintext(self):
        steps = re.split(r"(?m)^      - name: ", WORKFLOW)
        by_name = {}
        for step in steps[1:]:
            name, _, body = step.partition("\n")
            by_name[name.strip()] = body
        test_upload = by_name["Upload Windows test setup package"]
        self.assertIn("if: ${{ !inputs.production }}", test_upload)
        self.assertIn("rune-windows-x64-setup-test", test_upload)
        production_upload = by_name["Upload encrypted production setup handoff"]
        self.assertIn("if: ${{ inputs.production }}", production_upload)
        self.assertIn("rune-windows-x64-setup-production-encrypted", production_upload)
        self.assertIn(
            "windows-setup-handoff/WorkTime-*-windows-x64-setup.exe.enc",
            production_upload,
        )
        self.assertIn(
            "windows-setup-handoff/WorkTime-*-windows-x64-setup.exe.handoff.json",
            production_upload,
        )
        self.assertNotIn("windows-setup-out/WorkTime-", production_upload)
        encryption = by_name["Encrypt production setup for private handoff"]
        self.assertIn("handoff_public_key", encryption)
        self.assertIn("Protect-HandoffFile", encryption)
        self.assertIn("Remove-Item -LiteralPath $info.setup_exe -Force", encryption)
        self.assertIn(
            "Verify private handoff encryption roundtrip", WORKFLOW
        )
        self.assertIn("Unprotect-HandoffFile", WORKFLOW)
        crypto = (HERE / "handoff-crypto.ps1").read_text(encoding="utf-8")
        self.assertIn("RSAEncryptionPadding]::OaepSHA256", crypto)
        self.assertIn("CipherMode]::CBC", crypto)
        self.assertIn("HMACSHA256", crypto)
        self.assertIn("ciphertext equals plaintext", WORKFLOW)

    def test_package_workflow_runs_the_same_setup_checks_on_pull_requests(self):
        standalone = setup_steps(WORKFLOW)
        package = setup_steps(PACKAGE)
        shared = [name for name in standalone if name not in PRIVATE_HANDOFF_STEPS]
        self.assertIn("Run isolated Windows install test", shared)
        self.assertEqual(shared, [name for name in package if name in standalone])
        for name in shared:
            expected, actual = standalone[name], package[name]
            if name == "Check Windows signing contract":
                version = r"'0\.1\.0-alpha\.\d+'"
                expected = re.sub(version, "VERSION", expected)
                actual = re.sub(version, "VERSION", actual)
            if name == "Check console-free production guard":
                expected = expected.partition("elseif")[2]
                actual = actual.partition("elseif")[2]
            with self.subTest(step=name):
                self.assertTrue(expected)
                self.assertEqual(expected, actual)

        triggers = PACKAGE.split("  pull_request:\n", 1)[1].split("  push:\n", 1)[0]
        for path in ("packaging/rune/**", "packaging/windows-setup/**", "rune/**", "LICENSE"):
            self.assertIn(f'- "{path}"', triggers)

    def test_package_workflow_skips_only_verified_prose_on_pull_requests(self):
        positives = [
            ".github/workflows/rune-package.yml",
            "packaging/rune/**",
            "packaging/windows-setup/**",
            "rune/**",
            "LICENSE",
        ]
        patterns = workflow_paths("pull_request")
        self.assertEqual(
            patterns, positives + [f"!{path}" for path in PROSE_ONLY_PATHS]
        )
        self.assertEqual(
            workflow_paths("push"),
            [
                ".github/workflows/rune-package.yml",
                "rune/Cargo.lock",
                "rune/**/Cargo.toml",
                "rune/rust-toolchain.toml",
            ],
        )
        for path in PROSE_ONLY_PATHS:
            self.assertTrue((REPO / path).is_file(), path)
            with self.subTest(prose=path):
                self.assertTrue(path_filter_triggers(positives, [path]))
                self.assertFalse(path_filter_triggers(patterns, [path]))
        self.assertFalse(path_filter_triggers(patterns, list(PROSE_ONLY_PATHS)))
        for path in PACKAGING_INPUT_PATHS:
            with self.subTest(packaging_input=path):
                self.assertTrue(path_filter_triggers(patterns, [path]))
                self.assertTrue(
                    path_filter_triggers(patterns, ["rune/README.md", path])
                )
        for path in (
            ".github/workflows/rune-package.yml",
            "packaging/rune/build.py",
            "packaging/windows-setup/test_setup.py",
            "rune/Cargo.toml",
            "rune/src/app.rs",
        ):
            with self.subTest(mixed=path):
                self.assertTrue(
                    path_filter_triggers(
                        patterns, ["packaging/rune/README.md", path]
                    )
                )
        for changed_paths, expected in (
            (["rune/README.md", "rune/GUIDE.md"], True),
            (["rune/src/guide.rs", "rune/README.md"], True),
            (["rune/README.md", "rune/core/README.md"], False),
        ):
            with self.subTest(rename=changed_paths):
                self.assertEqual(
                    path_filter_triggers(patterns, changed_paths), expected
                )

    def test_package_workflow_reuses_the_portable_build_for_non_production_setup(self):
        setup_job = PACKAGE.split("\n  windows-x64-setup:\n", 1)[1].split(
            "\n  macos-arm64:\n", 1
        )[0]
        self.assertIn("if: ${{ inputs.production }}\n", setup_job)
        portable = PACKAGE.split("\n  windows-x64:\n", 1)[1].split(
            "\n  windows-x64-setup:\n", 1
        )[0]
        reusable = [
            "Verify installer policy tests",
            "Verify packaging guard tests",
            "Verify Windows signing guard tests",
            "Build per-user setup",
            "Verify Windows setup version metadata",
            "Check console-free production guard",
            "Run isolated Windows install test",
            "Write setup checksums",
            "Upload Windows setup package",
        ]
        package_steps = setup_steps(PACKAGE)
        self.assertEqual(
            [name for name in package_steps if name in reusable],
            reusable,
        )
        portable_steps = {}
        for step in re.split(r"(?m)^      - name: ", portable)[1:]:
            name, _, body = step.partition("\n")
            portable_steps[name.strip()] = body.strip()
        portable_names = list(portable_steps)
        self.assertEqual(
            [name for name in portable_names if name in reusable],
            reusable,
        )
        self.assertEqual(portable_names[-6:], reusable[3:])
        for name in reusable[:3]:
            self.assertLess(
                portable_names.index(name),
                portable_names.index("Build Work Time release"),
                name,
            )
        for name in reusable:
            self.assertTrue(
                portable_steps[name].startswith("if: ${{ !inputs.production }}\n"),
                name,
            )
            self.assertEqual(
                portable_steps[name]
                .removeprefix("if: ${{ !inputs.production }}\n")
                .strip(),
                package_steps[name],
                name,
            )


if __name__ == "__main__":
    unittest.main()
