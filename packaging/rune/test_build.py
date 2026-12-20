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
            b"CLERK_SECRET_KEY",
            b"pk_test_",
            b"sk_live_",
        ]:
            with self.subTest(marker=marker), self.assertRaises(SystemExit):
                build.verify_payload(payload + marker, self.settings)
