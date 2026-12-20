import argparse
import hashlib
import os
import re
import subprocess
from pathlib import Path

PRODUCTION_SHA256 = "e2a1a078615fe16dc50aac4850168f8f03642a6fb3e4782a623586e757d7573e"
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


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--production", action="store_true")
    args = parser.parse_args()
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


if __name__ == "__main__":
    main()
