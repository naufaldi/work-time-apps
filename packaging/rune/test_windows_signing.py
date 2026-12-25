import hashlib
import json
import tempfile
import unittest
from pathlib import Path

import release

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
TRUST_FILE = HERE / "windows-trust.json"
SETTINGS_FILE = HERE / "windows-signing.json"
CODE_SIGNING_EKU = "1.3.6.1.5.5.7.3.3"
PROFILE_EKU = "1.3.6.1.4.1.311.97.990309390.766961637.194916062.941502583"
PUBLISHER = "CN=Work Time Test Signer, O=Work Time Tests"
VERSION = "0.1.0-alpha.5"


def write_trust(root: Path, publishers=None, name="windows-trust.json") -> Path:
    if publishers is None:
        publishers = [{"subject": PUBLISHER, "identity": None}]
    path = root / name
    path.write_text(json.dumps({"publishers": publishers}), encoding="utf-8")
    return path


def make_inputs(root: Path) -> dict:
    root.mkdir(parents=True, exist_ok=True)
    setup = root / f"WorkTime-{VERSION}-windows-x64-setup.exe"
    exe = root / f"WorkTime-{VERSION}-windows-x64.exe"
    appimage = root / "work-time-linux-x64.AppImage"
    dmg = root / "work-time-macos-arm64.dmg"
    notices = root / "work-time-windows-x86_64" / "LICENSES"
    notices.mkdir(parents=True)
    setup.write_bytes(b"MZ-signed-setup")
    exe.write_bytes(b"MZ-signed-portable")
    appimage.write_bytes(b"\x7fELF-appimage")
    dmg.write_bytes(b"UDZO-dmg")
    (notices / "LICENSE").write_text("Apache License 2.0\n", encoding="utf-8")
    (notices / "THIRD-PARTY-NOTICES.md").write_text(
        "- crate\n", encoding="utf-8"
    )
    return {
        "linux_appimage": appimage,
        "windows_setup": setup,
        "windows_exe": exe,
        "windows_licenses": notices,
        "macos_dmg": dmg,
    }


def receipt(
    kind: str,
    sha256: str,
    *,
    publisher: str = PUBLISHER,
    ekus=None,
    version: str = VERSION,
    **overrides,
) -> dict:
    data = {
        "schema": 1,
        "artifact": kind,
        "sha256": sha256,
        "status": "Valid",
        "signed": True,
        "publisher_subject": publisher,
        "ekus": [CODE_SIGNING_EKU] if ekus is None else list(ekus),
        "timestamp": {
            "present": True,
            "rfc3161": True,
            "subject": "CN=Timestamp Test, O=Timestamp Tests",
            "not_before": "2026-12-23T00:00:00Z",
            "not_after": "2027-12-23T00:00:00Z",
        },
        "version_info": {
            "product_name": "Work Time",
            "product_version": version,
            "original_filename": (
                f"WorkTime-{version}-windows-x64-setup.exe"
                if kind == "setup"
                else "work-time.exe"
            ),
        },
        "verified_at": "2026-12-23T15:30:00Z",
    }
    data.update(overrides)
    return data


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class TrustContract(unittest.TestCase):
    def test_checked_in_trust_contract_uses_the_shared_publisher_pin_schema(self):
        self.assertTrue(TRUST_FILE.is_file(), "missing windows trust contract")
        trust = json.loads(TRUST_FILE.read_text(encoding="utf-8"))
        self.assertEqual(set(trust), {"publishers"})
        self.assertIsInstance(trust["publishers"], list)
        for publisher in trust["publishers"]:
            self.assertEqual(set(publisher), {"subject", "identity"})
            self.assertIsInstance(publisher["subject"], str)
            self.assertTrue(publisher["subject"].strip())
            if publisher["identity"] is not None:
                self.assertRegex(publisher["identity"], r"^\d+(?:\.\d+)+$")

        self.assertTrue(SETTINGS_FILE.is_file(), "missing signing settings")
        settings = json.loads(SETTINGS_FILE.read_text(encoding="utf-8"))
        self.assertEqual(
            set(settings), {"schema", "timestamp_url", "provider", "signpath"}
        )
        self.assertEqual(settings["schema"], 1)
        self.assertIsInstance(settings["timestamp_url"], str)
        self.assertEqual(settings["provider"], "local")
        self.assertEqual(
            settings["signpath"],
            {
                "organization_id": "",
                "project_slug": "",
                "signing_policy_slug": "",
                "app_artifact_configuration_slug": "",
                "setup_artifact_configuration_slug": "",
            },
        )

    def test_trust_loader_rejects_malformed_or_unreviewed_configuration(self):
        import windows_signing

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            loaded = windows_signing.load_trust(write_trust(root))
            self.assertEqual(
                loaded["publishers"],
                [{"subject": PUBLISHER, "identity": None}],
            )
            self.assertTrue(loaded["configured"])
            unconfigured = windows_signing.load_trust(write_trust(root, []))
            self.assertFalse(unconfigured["configured"])

            for raw in [
                [],
                {},
                {"publishers": None},
                {"publishers": ["CN=Not An Object"]},
                {"publishers": [{"subject": "", "identity": None}]},
                {"publishers": [{"subject": PUBLISHER}]},
                {"publishers": [{"subject": PUBLISHER, "identity": ""}]},
                {"publishers": [{"subject": PUBLISHER, "identity": "not-an-oid"}]},
                {"publishers": [{"subject": PUBLISHER, "identity": None, "x": 1}]},
                {"publishers": [], "extra": True},
                {
                    "publishers": [
                        {"subject": PUBLISHER, "identity": None},
                        {"subject": PUBLISHER, "identity": None},
                    ]
                },
            ]:
                with self.subTest(raw=raw):
                    path = root / "bad-trust.json"
                    path.write_text(json.dumps(raw), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        windows_signing.load_trust(path)

            bad_json = root / "bad.json"
            bad_json.write_text("{not json", encoding="utf-8")
            with self.assertRaises(ValueError):
                windows_signing.load_trust(bad_json)

    def test_signing_settings_loader_requires_http_timestamp_only_when_configured(self):
        import windows_signing

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "windows-signing.json"
            path.write_text(
                json.dumps({"schema": 1, "timestamp_url": ""}), encoding="utf-8"
            )
            settings = windows_signing.load_signing_settings(path)
            self.assertEqual(settings["timestamp_url"], "")
            self.assertIsNone(
                windows_signing.require_timestamp_url(
                    settings, signing_configured=False
                )
            )
            with self.assertRaises(ValueError):
                windows_signing.require_timestamp_url(
                    settings, signing_configured=True
                )

            path.write_text(
                json.dumps(
                    {
                        "schema": 1,
                        "timestamp_url": "http://timestamp.digicert.com",
                    }
                ),
                encoding="utf-8",
            )
            settings = windows_signing.load_signing_settings(path)
            self.assertEqual(
                windows_signing.require_timestamp_url(
                    settings, signing_configured=True
                ),
                "http://timestamp.digicert.com",
            )
            for raw in [
                {},
                {"schema": 2, "timestamp_url": ""},
                {"schema": 1},
                {"schema": 1, "timestamp_url": "ftp://tsa.invalid"},
                {"schema": 1, "timestamp_url": "http://tsa.invalid", "extra": True},
            ]:
                with self.subTest(raw=raw):
                    path.write_text(json.dumps(raw), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        windows_signing.load_signing_settings(path)


class ReleaseSigningGuard(unittest.TestCase):
    def _assemble(self, root, trust, inputs, receipts):
        return release.assemble(
            VERSION,
            root / "out",
            trust_path=trust,
            windows_exe_receipt=receipts.get("portable") if receipts else None,
            windows_setup_receipt=receipts.get("setup") if receipts else None,
            windows_installed_receipt=receipts.get("installed") if receipts else None,
            windows_installed_sha256=receipts.get("installed_sha256")
            if receipts
            else None,
            **inputs,
        )

    def _write_receipts(self, root: Path, inputs: dict, *, installed_sha=None):
        receipts = {
            "portable": root / "portable.json",
            "setup": root / "setup.json",
            "installed": root / "installed.json",
        }
        hashes = {
            "portable": sha256(inputs["windows_exe"]),
            "setup": sha256(inputs["windows_setup"]),
            "installed": installed_sha or sha256(inputs["windows_exe"]),
        }
        for kind, path in receipts.items():
            path.write_text(
                json.dumps(receipt(kind, hashes[kind])), encoding="utf-8"
            )
        receipts["installed_sha256"] = installed_sha or hashes["installed"]
        return receipts

    def test_unconfigured_trust_keeps_unsigned_release_wording(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(root, [])
            created = self._assemble(root, trust, inputs, {})
            notes = created["INSTALL.md"].read_text(encoding="utf-8")
            self.assertIn("Not code-signed", notes)
            self.assertIn("The setup and exe are unsigned", notes)
            self.assertNotIn("Authenticode-signed by", notes)
            self.assertIn("ad hoc signed only and not notarized", notes)

    def test_configured_trust_requires_three_verified_receipts_and_updates_notes_and_checksums(
        self,
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(root)
            receipts = self._write_receipts(root, inputs)
            created = self._assemble(root, trust, inputs, receipts)
            names = release.asset_names(VERSION)
            notes = created["INSTALL.md"].read_text(encoding="utf-8")
            self.assertIn("Authenticode-signed by CN=Work Time Test Signer", notes)
            self.assertNotIn("Not code-signed", notes)
            self.assertNotIn("The setup and exe are unsigned", notes)
            self.assertIn("SmartScreen reputation builds over time", notes)
            self.assertIn("ad hoc signed only and not notarized", notes)
            self.assertIn("Linux is unsigned", notes)
            checksums = created["SHA256SUMS.txt"].read_text(encoding="utf-8")
            self.assertIn(
                f"{sha256(inputs['windows_setup'])}  {names['windows_setup']}",
                checksums,
            )
            self.assertIn(
                f"{sha256(inputs['windows_exe'])}  {names['windows_exe']}",
                checksums,
            )

    def test_configured_trust_rejects_missing_receipt_for_each_windows_artifact(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(root)
            receipts = self._write_receipts(root, inputs)
            for missing in ("portable", "setup", "installed"):
                with self.subTest(missing=missing):
                    partial = dict(receipts)
                    partial.pop(missing)
                    if missing == "installed":
                        partial["installed_sha256"] = receipts["installed_sha256"]
                    with self.assertRaises(ValueError):
                        self._assemble(root, trust, inputs, partial)

    def test_configured_trust_rejects_invalid_setup_receipt_fields(self):
        cases = {
            "wrong artifact": {"artifact": "portable"},
            "not signed": {"signed": False},
            "invalid status": {"status": "UnknownError"},
            "unexpected publisher": {"publisher_subject": "CN=Someone Else"},
            "missing code signing eku": {"ekus": ["1.3.6.1.4.1.311.97.1.0"]},
            "missing timestamp": {
                "timestamp": {"present": False, "rfc3161": False, "subject": ""}
            },
            "non rfc3161": {
                "timestamp": {
                    "present": True,
                    "rfc3161": False,
                    "subject": "CN=Legacy Timestamp",
                }
            },
            "wrong product name": {
                "version_info": {
                    "product_name": "Other App",
                    "product_version": VERSION,
                    "original_filename": f"WorkTime-{VERSION}-windows-x64-setup.exe",
                }
            },
            "wrong product version": {
                "version_info": {
                    "product_name": "Work Time",
                    "product_version": "0.1.0",
                    "original_filename": f"WorkTime-{VERSION}-windows-x64-setup.exe",
                }
            },
            "wrong original filename": {
                "version_info": {
                    "product_name": "Work Time",
                    "product_version": VERSION,
                    "original_filename": "setup.exe",
                }
            },
            "missing version info": {"version_info": None},
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(root)
            for label, patch in cases.items():
                with self.subTest(case=label):
                    receipts = self._write_receipts(root, inputs)
                    setup_receipt = receipt(
                        "setup", sha256(inputs["windows_setup"]), **patch
                    )
                    receipts["setup"].write_text(
                        json.dumps(setup_receipt), encoding="utf-8"
                    )
                    with self.assertRaises(ValueError):
                        self._assemble(root, trust, inputs, receipts)

    def test_configured_trust_rejects_wrong_hash_malformed_and_tampered_artifacts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(root)
            for case in ["wrong hash", "malformed json", "non-object receipt"]:
                with self.subTest(case=case):
                    receipts = self._write_receipts(root, inputs)
                    if case == "wrong hash":
                        data = json.loads(receipts["portable"].read_text())
                        data["sha256"] = "0" * 64
                        receipts["portable"].write_text(json.dumps(data))
                    elif case == "malformed json":
                        receipts["portable"].write_text("{broken", encoding="utf-8")
                    else:
                        receipts["portable"].write_text("[]", encoding="utf-8")
                    with self.assertRaises(ValueError):
                        self._assemble(root, trust, inputs, receipts)
            receipts = self._write_receipts(root, inputs)
            inputs["windows_exe"].write_bytes(b"MZ-tampered-after-signing")
            with self.assertRaises(ValueError):
                self._assemble(root, trust, inputs, receipts)

    def test_configured_trust_requires_profile_eku_only_when_publisher_entry_has_identity(
        self,
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(
                root, [{"subject": PUBLISHER, "identity": PROFILE_EKU}]
            )
            receipts = self._write_receipts(root, inputs)
            with self.assertRaises(ValueError):
                self._assemble(root, trust, inputs, receipts)

            for kind in ("portable", "setup", "installed"):
                path = receipts[kind]
                data = json.loads(path.read_text())
                data["ekus"].append(PROFILE_EKU)
                path.write_text(json.dumps(data))
            created = self._assemble(root, trust, inputs, receipts)
            self.assertTrue(created["INSTALL.md"].is_file())

    def test_configured_trust_accepts_one_matching_publisher_during_planned_rotation(
        self,
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(
                root,
                [
                    {"subject": "CN=Old Publisher", "identity": None},
                    {"subject": PUBLISHER, "identity": None},
                ],
            )
            receipts = self._write_receipts(root, inputs)
            created = self._assemble(root, trust, inputs, receipts)
            self.assertIn(
                "Authenticode-signed by CN=Work Time Test Signer, O=Work Time Tests",
                created["INSTALL.md"].read_text(encoding="utf-8"),
            )

    def test_configured_trust_rejects_installed_receipt_hash_not_matching_build_info(
        self,
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(root)
            receipts = self._write_receipts(root, inputs)
            receipts["installed_sha256"] = "1" * 64
            with self.assertRaises(ValueError):
                self._assemble(root, trust, inputs, receipts)
            receipts = self._write_receipts(root, inputs)
            receipts["installed_sha256"] = None
            with self.assertRaises(ValueError):
                self._assemble(root, trust, inputs, receipts)


    def test_configured_trust_rejects_portable_or_installed_version_metadata_mismatch(
        self,
    ):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            inputs = make_inputs(root / "in")
            trust = write_trust(root)
            for kind in ("portable", "installed"):
                with self.subTest(kind=kind):
                    receipts = self._write_receipts(root, inputs)
                    data = json.loads(receipts[kind].read_text())
                    data["version_info"]["original_filename"] = (
                        f"WorkTime-{VERSION}-windows-x64-setup.exe"
                    )
                    receipts[kind].write_text(json.dumps(data))
                    with self.assertRaises(ValueError):
                        self._assemble(root, trust, inputs, receipts)
                    receipts = self._write_receipts(root, inputs)
                    data = json.loads(receipts[kind].read_text())
                    data["version_info"]["product_version"] = "0.1.0"
                    receipts[kind].write_text(json.dumps(data))
                    with self.assertRaises(ValueError):
                        self._assemble(root, trust, inputs, receipts)


class SignPathProviderAndState(unittest.TestCase):
    SIGNPATH_FIELDS = {
        "organization_id": "org-123",
        "project_slug": "work-time",
        "signing_policy_slug": "release-signing",
        "app_artifact_configuration_slug": "windows-app",
        "setup_artifact_configuration_slug": "windows-setup",
    }

    def _settings(self, root: Path, **overrides) -> Path:
        settings = {
            "schema": 1,
            "timestamp_url": "",
            "provider": "signpath",
            "signpath": dict(self.SIGNPATH_FIELDS),
        }
        settings.update(overrides)
        path = root / "settings.json"
        path.write_text(json.dumps(settings), encoding="utf-8")
        return path

    def test_signpath_requires_full_config_only_when_trust_is_configured(self):
        import windows_signing

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            settings = windows_signing.load_signing_settings(self._settings(root))
            self.assertEqual(settings["provider"], "signpath")
            self.assertIsNone(
                windows_signing.require_timestamp_url(
                    settings, signing_configured=True
                )
            )
            configured = windows_signing.require_signpath_config(
                settings, trust_configured=True
            )
            self.assertEqual(configured["project_slug"], "work-time")
            self.assertIsNone(
                windows_signing.require_signpath_config(
                    settings, trust_configured=False
                )
            )
            missing = dict(self.SIGNPATH_FIELDS)
            missing["setup_artifact_configuration_slug"] = ""
            path = self._settings(root, signpath=missing)
            settings = windows_signing.load_signing_settings(path)
            self.assertIsNone(
                windows_signing.require_signpath_config(
                    settings, trust_configured=False
                )
            )
            with self.assertRaises(ValueError):
                windows_signing.require_signpath_config(
                    settings, trust_configured=True
                )
            for bad in [
                {"schema": 1, "timestamp_url": "", "provider": "azure"},
                {
                    "schema": 1,
                    "timestamp_url": "",
                    "provider": "signpath",
                    "signpath": {**self.SIGNPATH_FIELDS, "extra": "x"},
                },
                {
                    "schema": 1,
                    "timestamp_url": "",
                    "provider": "signpath",
                    "signpath": {**self.SIGNPATH_FIELDS, "project_slug": "bad slug!"},
                },
                {
                    "schema": 1,
                    "timestamp_url": "",
                    "provider": "signpath",
                    "signpath": {**self.SIGNPATH_FIELDS, "organization_id": "x\ny"},
                },
            ]:
                with self.subTest(bad=bad):
                    path = root / "bad-settings.json"
                    path.write_text(json.dumps(bad), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        windows_signing.load_signing_settings(path)

    def test_status_github_output_gates_integration_on_configured_trust(self):
        import subprocess
        import sys

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            empty_trust = write_trust(root, [], name="empty-trust.json")
            configured_trust = write_trust(
                root, [{"subject": PUBLISHER, "identity": None}]
            )
            settings = self._settings(root)
            script = str(HERE / "windows_signing.py")

            def run(trust, settings_path, release="0.1.0-alpha.5"):
                return subprocess.run(
                    [
                        sys.executable,
                        "-B",
                        script,
                        "status",
                        "--trust",
                        str(trust),
                        "--settings",
                        str(settings_path),
                        "--format",
                        "github-output",
                        "--release-version",
                        release,
                    ],
                    capture_output=True,
                    text=True,
                )

            disabled = run(empty_trust, settings)
            self.assertEqual(disabled.returncode, 0, disabled.stderr)
            self.assertIn("configured=false", disabled.stdout.splitlines())
            self.assertIn("provider=signpath", disabled.stdout.splitlines())

            enabled = run(configured_trust, settings)
            self.assertEqual(enabled.returncode, 0, enabled.stderr)
            lines = enabled.stdout.splitlines()
            for expected in [
                "configured=true",
                "provider=signpath",
                "release_version=0.1.0-alpha.5",
                "signpath_organization_id=org-123",
                "signpath_project_slug=work-time",
                "signpath_signing_policy_slug=release-signing",
                "signpath_app_artifact_configuration_slug=windows-app",
                "signpath_setup_artifact_configuration_slug=windows-setup",
            ]:
                self.assertIn(expected, lines)

            missing = dict(self.SIGNPATH_FIELDS)
            missing["organization_id"] = ""
            missing_settings = self._settings(root, signpath=missing)
            bad = run(configured_trust, missing_settings)
            self.assertNotEqual(bad.returncode, 0)

            bad_version = run(configured_trust, settings, release="../bad")
            self.assertNotEqual(bad_version.returncode, 0)

            local_settings = root / "local.json"
            local_settings.write_text(
                json.dumps(
                    {
                        "schema": 1,
                        "timestamp_url": "http://timestamp.digicert.com",
                    }
                ),
                encoding="utf-8",
            )
            local = run(configured_trust, local_settings)
            self.assertEqual(local.returncode, 0, local.stderr)
            self.assertIn("provider=local", local.stdout.splitlines())

    def test_accept_and_stage_scripts_verify_returned_files_before_copy(self):
        stage = (HERE / "stage-signpath-artifact.ps1").read_text(encoding="utf-8")
        accept = (HERE / "accept-signpath-artifact.ps1").read_text(encoding="utf-8")
        for expected in [
            "Get-AuthenticodeSignature",
            "NotSigned",
            "Assert-WindowsVersionInfo",
            "Test-Path",
            "Copy-Item",
        ]:
            self.assertIn(expected, stage)
        for expected in [
            "ReparsePoint",
            "verify-windows-signature.ps1",
            "receipt.sha256",
            "BuildInfoPath",
            "setup_exe_sha256",
            "Get-FileHash",
            "Commit-StagedFile",
            "Restore-CommittedFile",
            "-Path $tempDestination",
            "Retained backups",
        ]:
            self.assertIn(expected, accept)
        verify_index = accept.index("& $verifyScript -Path $tempDestination")
        placement_index = accept.index(
            "Commit-StagedFile -StagedPath $tempDestination -TargetPath $destinationFull"
        )
        receipt_commit_index = accept.index(
            "Commit-StagedFile -StagedPath $tempReceipt -TargetPath $receiptFull"
        )
        self.assertLess(verify_index, placement_index)
        self.assertLess(placement_index, receipt_commit_index)
        self.assertIn("Refusing existing SignPath staging directory", stage)
        self.assertNotIn("Remove-Item -LiteralPath $stageFull -Recurse", stage)


class SigningWorkflowWiring(unittest.TestCase):
    PACKAGE = (REPO / ".github/workflows/rune-package.yml").read_text(
        encoding="utf-8"
    )
    SETUP_WORKFLOW = (REPO / ".github/workflows/rune-windows-setup.yml").read_text(
        encoding="utf-8"
    )
    BUILD_PS1 = (
        REPO / "packaging/windows-setup/build.ps1"
    ).read_text(encoding="utf-8")

    def job(self, workflow: str, name: str, next_name: str) -> str:
        start = workflow.index(f"  {name}:\n")
        end = workflow.index(f"\n  {next_name}:\n", start)
        return workflow[start:end]

    def test_portable_job_signs_before_packaging_and_verifies_final_exe(self):
        job = self.job(self.PACKAGE, "windows-x64", "windows-x64-setup")
        self.assertIn("windows_signing.py status", job)
        self.assertIn("Sign Windows portable executable", job)
        self.assertIn("sign-windows.ps1", job)
        self.assertIn("verify-windows-signature.ps1", job)
        self.assertIn("-Artifact portable", job)
        self.assertIn("rune-bundle-out/windows-signing.json", job)
        self.assertIn("test-windows-signing.ps1", job)
        self.assertLess(
            job.index("test-windows-signing.ps1"),
            job.index("Build Work Time release"),
        )
        self.assertLess(
            job.index("Sign Windows portable executable"),
            job.index("Package portable zip"),
        )
        self.assertGreater(
            job.index("-Artifact portable"), job.index("Package portable zip")
        )
        upload = job.split("- name: Upload Windows package", 1)[1]
        self.assertIn("rune-bundle-out/windows-signing.json", upload)

    def test_setup_job_signs_app_then_setup_and_verifies_before_install_test(self):
        job = self.job(self.PACKAGE, "windows-x64-setup", "macos-arm64")
        self.assertIn("windows_signing.py status", job)
        self.assertIn("Sign Windows setup app executable", job)
        self.assertIn("$params.Sign = $true", job)
        self.assertNotIn("SIGNING_REQUIRED", self.PACKAGE)
        self.assertIn("Verify Windows setup app signature", job)
        self.assertIn("Verify Windows setup signature", job)
        self.assertIn("verify-windows-signature.ps1", job)
        self.assertIn("-Artifact setup", job)
        self.assertIn("-Artifact installed", job)
        self.assertIn("windows-setup-out/windows-app-signing.json", job)
        self.assertIn("windows-setup-out/windows-setup-signing.json", job)
        self.assertLess(
            job.index("Sign Windows setup app executable"),
            job.index("./packaging/windows-setup/build.ps1"),
        )
        self.assertLess(
            job.index("./packaging/windows-setup/build.ps1"),
            job.index("Verify Windows setup signature"),
        )
        self.assertLess(
            job.index("Verify Windows setup signature"),
            job.index("- name: Write setup checksums"),
        )
        self.assertLess(
            job.index("-Artifact setup"),
            job.index("- name: Run isolated Windows install test"),
        )
        upload = job.split(
            "name: rune-windows-x64-setup-${{ inputs.production && 'production' || 'test' }}",
            1,
        )[1]
        self.assertIn("windows-setup-out/windows-app-signing.json", upload)
        self.assertIn("windows-setup-out/windows-setup-signing.json", upload)

    def test_non_windows_jobs_never_run_the_windows_signing_self_test(self):
        for name, next_name in [
            ("linux-x64", "windows-x64"),
            ("macos-arm64", "release-assets"),
        ]:
            with self.subTest(job=name):
                job = self.job(self.PACKAGE, name, next_name)
                self.assertNotIn("test-windows-signing.ps1", job)
                self.assertNotIn("sign-windows.ps1", job)

    def test_build_ps1_signs_setup_before_recording_hashes(self):
        self.assertIn("[switch]$Sign", self.BUILD_PS1)
        self.assertIn("sign-windows.ps1", self.BUILD_PS1)
        self.assertLess(
            self.BUILD_PS1.index("sign-windows.ps1"),
            self.BUILD_PS1.index("setup_exe_sha256"),
        )
        self.assertIn("if ($Sign)", self.BUILD_PS1)

    def test_private_handoff_workflow_signs_verifies_and_uploads_receipts(self):
        wf = self.SETUP_WORKFLOW
        self.assertIn("windows_signing.py status", wf)
        self.assertIn("Sign Windows setup app executable", wf)
        self.assertIn("$params.Sign = $true", wf)
        self.assertNotIn("SIGNING_REQUIRED", wf)
        self.assertIn("Verify Windows setup app signature", wf)
        self.assertIn("Verify Windows setup signature", wf)
        self.assertIn("-Artifact setup", wf)
        self.assertIn("-Artifact installed", wf)
        self.assertLess(
            wf.index("Sign Windows setup app executable"),
            wf.index("./packaging/windows-setup/build.ps1"),
        )
        self.assertLess(
            wf.index("./packaging/windows-setup/build.ps1"),
            wf.index("Verify Windows setup signature"),
        )
        self.assertLess(
            wf.index("Verify Windows setup signature"),
            wf.index("- name: Encrypt production setup for private handoff"),
        )
        self.assertIn("windows-setup-out/windows-app-signing.json", wf)
        self.assertIn("windows-setup-out/windows-setup-signing.json", wf)
        self.assertIn("test-windows-signing.ps1", wf)

    def test_release_assembly_requires_and_consumes_windows_receipts(self):
        release_job = self.PACKAGE.split("  release-assets:\n", 1)[1]
        for flag in (
            "--trust",
            "--windows-exe-receipt",
            "--windows-setup-receipt",
            "--windows-installed-receipt",
            "--windows-installed-sha256",
        ):
            self.assertIn(flag, release_job)
        self.assertIn("windows-setup-out/windows-app-signing.json", release_job)
        self.assertIn("windows-setup-out/windows-setup-signing.json", release_job)
        self.assertIn("windows-signing.json", release_job)
        self.assertIn(
            "windows_signing",
            (REPO / "packaging/rune/release.py").read_text(encoding="utf-8"),
        )

    def test_workflows_bind_release_version_as_data_before_shell_use(self):
        for name, workflow in [
            ("package", self.PACKAGE),
            ("private", self.SETUP_WORKFLOW),
        ]:
            with self.subTest(workflow=name):
                self.assertIn(
                    "RELEASE_VERSION: ${{ steps.signing.outputs.release_version }}",
                    workflow,
                )
                self.assertIn('--release-version "$env:RELEASE_VERSION"', workflow)
                self.assertNotIn('--release-version "${{ inputs.release_version', workflow)
                self.assertNotIn('-Version "${{ inputs.release_version', workflow)
        self.assertIn(
            "RELEASE_VERSION: ${{ steps.version.outputs.release_version }}",
            self.PACKAGE.split("  release-assets:\n", 1)[1],
        )

    def test_signpath_steps_are_opt_in_pinned_read_only_and_ordered(self):
        for job_name, next_name in [
            ("windows-x64", "windows-x64-setup"),
            ("windows-x64-setup", "macos-arm64"),
        ]:
            with self.subTest(job=job_name):
                job = self.job(self.PACKAGE, job_name, next_name)
                self.assertIn("actions: read", job)
                self.assertIn("contents: read", job)
                self.assertNotIn("contents: write", job)
                self.assertNotIn("actions: write", job)
                self.assertIn(
                    "signpath/github-action-submit-signing-request@f6fab66967157cd0cb21458b70a4dcf0d0c273eb",
                    job,
                )
                self.assertIn("secrets.SIGNPATH_API_TOKEN", job)
                self.assertIn("steps.signing.outputs.provider == 'signpath'", job)
                self.assertIn("stage-signpath-artifact.ps1", job)
                self.assertIn("accept-signpath-artifact.ps1", job)
                self.assertIn("steps.signing.outputs.provider == 'local'", job)
                upload = job.split("- name: Upload Windows package", 1)
                if len(upload) == 2:
                    signpath_part = job[: job.index("- name: Build pinned rune CLI")]
                    self.assertIn("signpath-app-unsigned", signpath_part)
                self.assertNotIn("SIGNING_REQUIRED", job)
        portable = self.job(self.PACKAGE, "windows-x64", "windows-x64-setup")
        self.assertLess(
            portable.index("Accept signed Windows app from SignPath"),
            portable.index("Package portable zip"),
        )
        setup = self.job(self.PACKAGE, "windows-x64-setup", "macos-arm64")
        self.assertLess(
            setup.index("Accept signed Windows app from SignPath"),
            setup.index("./packaging/windows-setup/build.ps1"),
        )
        self.assertLess(
            setup.index("./packaging/windows-setup/build.ps1"),
            setup.index("Sign Windows setup with SignPath"),
        )
        self.assertLess(
            setup.index("Sign Windows setup with SignPath"),
            setup.index("Accept signed Windows setup from SignPath"),
        )
        self.assertLess(
            setup.index("Accept signed Windows setup from SignPath"),
            setup.index("- name: Run isolated Windows install test"),
        )
        self.assertIn("-BuildInfoPath windows-setup-out/build-info.json", setup)
        self.assertIn("check-windows-version.ps1", portable)
        self.assertIn("check-windows-version.ps1", setup)
        self.assertIn("--release-version", portable)
        self.assertIn("--release-version", setup)

    def test_private_handoff_workflow_refuses_signpath_and_never_uploads_plaintext(self):
        wf = self.SETUP_WORKFLOW
        self.assertNotIn("signpath/github-action-submit-signing-request", wf)
        self.assertNotIn("SIGNPATH_API_TOKEN", wf)
        self.assertIn("steps.signing.outputs.provider != 'local'", wf)
        self.assertIn("Refuse unsupported SignPath", wf)
        self.assertIn("--release-version", wf)
        self.assertIn("check-windows-version.ps1", wf)

    def test_isolated_windows_signing_self_test_uses_throwaway_cert_and_cleans_up(
        self,
    ):
        script = (REPO / "packaging/rune/test-windows-signing.ps1").read_text(
            encoding="utf-8"
        )
        for expected in (
            "New-SelfSignedCertificate",
            "Add-TestCertificateToRoot",
            "certutil",
            "sign-windows.ps1",
            "verify-windows-signature.ps1",
            "HashMismatch",
            "No installed Windows code signing certificate",
            "test-windows-signing.iss",
            "legacy countersignature",
            "wrong publisher",
            "unsigned",
            "RFC3161",
            "Remove-Item",
            "stage-signpath-artifact.ps1",
            "accept-signpath-artifact.ps1",
            "signpath_selftest=ok",
        ):
            self.assertIn(expected, script)
        self.assertIn("test-windows-signing.ps1", self.PACKAGE)
        self.assertIn("test-windows-signing.ps1", self.SETUP_WORKFLOW)


if __name__ == "__main__":
    unittest.main()
