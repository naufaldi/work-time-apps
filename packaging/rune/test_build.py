import unittest
from typing import ClassVar

import build


class DesktopBuild(unittest.TestCase):
    settings: ClassVar[dict] = {
        "WORK_TIME_CLERK_ISSUER": "https://clerk.example.invalid",
        "WORK_TIME_CLERK_CLIENT_ID": "fixture",
        "WORK_TIME_CLERK_SIGN_UP_URL": "https://accounts.example.invalid/sign-up",
        "WORK_TIME_SYNC_URL": "https://sync.example.invalid",
    }

    def test_test_packages_are_offline_even_with_inherited_settings(self):
        source = {**self.settings, "PATH": "/bin", "WORK_TIME_DATA_DIR": "/unused"}
        env = build.build_environment(source, False)
        self.assertEqual(env, {"PATH": "/bin", **dict.fromkeys(self.settings, "")})

    def test_production_cannot_be_selected_by_a_pr_or_other_branch(self):
        for event, ref in [
            ("pull_request", "refs/heads/main"),
            ("workflow_dispatch", "refs/heads/other"),
        ]:
            with self.subTest(event=event), self.assertRaises(SystemExit):
                build.build_environment(
                    {"GITHUB_EVENT_NAME": event, "GITHUB_REF": ref}, True
                )

    def test_only_the_reviewed_set_can_be_packaged(self):
        digest = build.fingerprint(self.settings)
        self.assertEqual(
            build.production_settings(self.settings, digest), self.settings
        )
        for key in self.settings:
            for value in ["", "stale"]:
                with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                    build.production_settings({**self.settings, key: value}, digest)
        with self.assertRaises(ValueError):
            build.production_settings(self.settings, None)

    def test_review_cannot_enable_development_or_unsafe_urls(self):
        for key, value in [
            ("WORK_TIME_CLERK_ISSUER", "https://test.clerk.accounts.dev"),
            ("WORK_TIME_CLERK_SIGN_UP_URL", "https://accounts.example.invalid/sign-in"),
            ("WORK_TIME_SYNC_URL", "https://work-time-sync-staging.example.invalid"),
            ("WORK_TIME_SYNC_URL", "https://sync.example.invalid/v1"),
            ("WORK_TIME_SYNC_URL", "http://localhost"),
        ]:
            settings = {**self.settings, key: value}
            with self.subTest(key=key, value=value), self.assertRaises(ValueError):
                build.production_settings(settings, build.fingerprint(settings))

    def test_payload_requires_every_production_setting_and_rejects_staging_or_test_markers(
        self,
    ):
        payload = (
            b"prefix:"
            + b"|".join(value.encode() for value in self.settings.values())
            + b":suffix"
        )
        build.verify_payload(payload, self.settings)
        for key in self.settings:
            with self.subTest(missing=key), self.assertRaises(SystemExit):
                build.verify_payload(
                    payload.replace(self.settings[key].encode(), b""), self.settings
                )
        for marker in [
            b"https://clerk.accounts.dev",
            b"work-time-sync-staging.example.invalid",
            b"e2e_advance",
            b"clock-offset-ms",
            b"update-test.json",
            b"CLERK_SECRET_KEY",
            b"pk_test_",
            b"sk_live_",
        ]:
            with self.subTest(marker=marker), self.assertRaises(SystemExit):
                build.verify_payload(payload + marker, self.settings)

    def test_windows_release_version_file_is_validated_and_controlled(self):
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "rune-target"
            written = build.prepare_windows_version("0.1.0-alpha.5", target)
            self.assertEqual(
                written.read_text(encoding="utf-8").strip(), "0.1.0-alpha.5"
            )
            for bad in ["", "v0.1.0", "../bad", "0.1", "1.2.3\n"]:
                with self.subTest(bad=bad), self.assertRaises(ValueError):
                    build.prepare_windows_version(bad, target)
            self.assertIsNone(build.prepare_windows_version(None, target))
            self.assertFalse(written.exists())
        build_rs = (
            Path(__file__).resolve().parents[2] / "rune" / "build.rs"
        ).read_text(encoding="utf-8")
        for expected in [
            "windows-version.txt",
            "ProductName",
            "Work Time",
            "ProductVersion",
            "OriginalFilename",
            "work-time.exe",
        ]:
            self.assertIn(expected, build_rs)

    def test_release_windows_exe_must_use_gui_subsystem_not_console(self):
        def image(subsystem=2, *, magic=0x20B, signature=b"PE\0\0"):
            pe_offset = 0x40
            payload = bytearray(pe_offset + 24 + 70)
            payload[:2] = b"MZ"
            payload[0x3C:0x40] = pe_offset.to_bytes(4, "little")
            payload[pe_offset : pe_offset + 4] = signature
            payload[pe_offset + 24 : pe_offset + 26] = magic.to_bytes(2, "little")
            offset = pe_offset + 24 + 68
            payload[offset : offset + 2] = subsystem.to_bytes(2, "little")
            return bytes(payload)

        gui = image(2)
        console = image(3)
        self.assertEqual(build.windows_pe_subsystem(gui), 2)
        self.assertEqual(build.verify_windows_subsystem(gui), 2)
        self.assertEqual(build.verify_windows_subsystem(console, 3), 3)
        for payload in [console, image(1)]:
            with self.assertRaises(SystemExit):
                build.verify_windows_subsystem(payload)
        for payload in [
            b"",
            b"MZ",
            gui[:-1],
            b"\0" * 0x40,
            image(2, signature=b"NE\0\0"),
            image(2, magic=0x999),
        ]:
            with self.assertRaises(SystemExit):
                build.windows_pe_subsystem(payload)
