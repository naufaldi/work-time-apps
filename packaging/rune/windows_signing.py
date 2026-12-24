import argparse
import json
import re
from pathlib import Path

HERE = Path(__file__).resolve().parent
DEFAULT_TRUST_PATH = HERE / "windows-trust.json"
DEFAULT_SETTINGS_PATH = HERE / "windows-signing.json"
SCHEMA = 1
CODE_SIGNING_EKU = "1.3.6.1.5.5.7.3.3"
OID_PATTERN = re.compile(r"^\d+(?:\.\d+)+$")
SHA256_PATTERN = re.compile(r"^[0-9a-f]{64}$")
VERSION_PATTERN = re.compile(
    r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
    r"(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$"
)
TIMESTAMP_URL_PATTERN = re.compile(r"^https?://[A-Za-z0-9.-]+(?::[0-9]+)?(?:/\S*)?$")
SAFE_ID_PATTERN = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$")
PROVIDERS = ("local", "signpath")
SIGNPATH_KEYS = (
    "organization_id",
    "project_slug",
    "signing_policy_slug",
    "app_artifact_configuration_slug",
    "setup_artifact_configuration_slug",
)
ARTIFACTS = ("setup", "portable", "installed")


def _read_json(path, label):
    path = Path(path)
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise ValueError(f"Missing or unreadable {label}: {path}") from error
    try:
        return json.loads(text)
    except json.JSONDecodeError as error:
        raise ValueError(f"Invalid JSON in {label}: {path}") from error


def load_trust(path=None):
    path = Path(path) if path is not None else DEFAULT_TRUST_PATH
    data = _read_json(path, "Windows signing trust contract")
    if not isinstance(data, dict) or set(data) != {"publishers"}:
        raise ValueError("Windows trust contract must contain only a publishers list")
    publishers = data["publishers"]
    if not isinstance(publishers, list):
        raise ValueError("Windows trust publishers must be a list")
    normalized = []
    seen = set()
    for entry in publishers:
        if not isinstance(entry, dict) or set(entry) != {"subject", "identity"}:
            raise ValueError("Each Windows publisher needs subject and identity")
        subject = entry["subject"]
        identity = entry["identity"]
        if (
            not isinstance(subject, str)
            or not subject.strip()
            or subject != subject.strip()
        ):
            raise ValueError("Windows publisher subject must be a non-empty exact string")
        if identity is not None and (
            not isinstance(identity, str) or not OID_PATTERN.fullmatch(identity)
        ):
            raise ValueError(
                f"Windows publisher identity must be a profile EKU OID or null: {identity!r}"
            )
        key = (subject, identity)
        if key in seen:
            raise ValueError("Duplicate Windows publisher entry")
        seen.add(key)
        normalized.append({"subject": subject, "identity": identity})
    return {"publishers": normalized, "configured": bool(normalized)}


def load_signing_settings(path=None):
    path = Path(path) if path is not None else DEFAULT_SETTINGS_PATH
    data = _read_json(path, "Windows signing settings")
    if not isinstance(data, dict):
        raise ValueError("Windows signing settings must be a JSON object")
    required = {"schema", "timestamp_url"}
    allowed = required | {"provider", "signpath"}
    missing = sorted(required - set(data))
    if missing:
        raise ValueError(f"Windows signing settings missing: {', '.join(missing)}")
    unknown = sorted(set(data) - allowed)
    if unknown:
        raise ValueError(f"Unsupported Windows signing settings keys: {', '.join(unknown)}")
    schema = data["schema"]
    if isinstance(schema, bool) or schema != SCHEMA:
        raise ValueError(f"Unsupported Windows signing settings schema: {schema!r}")
    timestamp_url = data["timestamp_url"]
    if not isinstance(timestamp_url, str):
        raise ValueError("Windows signing timestamp_url must be a string")
    if timestamp_url and not TIMESTAMP_URL_PATTERN.fullmatch(timestamp_url):
        raise ValueError(f"Invalid Windows signing timestamp_url: {timestamp_url!r}")
    provider = data.get("provider", "local")
    if provider not in PROVIDERS:
        raise ValueError(f"Unsupported Windows signing provider: {provider!r}")
    signpath = data.get("signpath")
    if signpath is None:
        signpath = dict.fromkeys(SIGNPATH_KEYS, "")
    if not isinstance(signpath, dict) or set(signpath) != set(SIGNPATH_KEYS):
        raise ValueError(
            "Windows signing signpath must contain exactly: " + ", ".join(SIGNPATH_KEYS)
        )
    normalized_signpath = {}
    for key in SIGNPATH_KEYS:
        value = signpath[key]
        if not isinstance(value, str):
            raise ValueError(f"Windows signing signpath.{key} must be a string")
        if value and not SAFE_ID_PATTERN.fullmatch(value):
            raise ValueError(f"Invalid Windows signing signpath.{key}: {value!r}")
        normalized_signpath[key] = value
    return {
        "schema": SCHEMA,
        "timestamp_url": timestamp_url,
        "provider": provider,
        "signpath": normalized_signpath,
    }


def require_timestamp_url(settings, *, signing_configured):
    timestamp_url = settings["timestamp_url"]
    if timestamp_url:
        return timestamp_url
    if settings["provider"] == "local" and signing_configured:
        raise ValueError(
            "Windows signing is configured but windows-signing.json has no timestamp_url"
        )
    return None


def require_signpath_config(settings, *, trust_configured):
    if settings["provider"] != "signpath" or not trust_configured:
        return None
    fields = settings["signpath"]
    missing = [key for key in SIGNPATH_KEYS if not fields[key]]
    if missing:
        raise ValueError(
            "SignPath signing is configured but windows-signing.json is missing: "
            + ", ".join(missing)
        )
    return fields


def _validate_sha256(value, label):
    if not isinstance(value, str) or not SHA256_PATTERN.fullmatch(value):
        raise ValueError(f"{label} must be a lowercase SHA-256 hex digest")
    return value


def validate_receipt(
    receipt,
    *,
    artifact,
    trust,
    expected_sha256,
    version=None,
    path=None,
):
    if artifact not in ARTIFACTS:
        raise ValueError(f"Unknown Windows signing artifact: {artifact!r}")
    label = f"Windows {artifact} signature receipt"
    if path is not None:
        label += f" ({path})"
    if not isinstance(receipt, dict):
        raise ValueError(f"{label} must be a JSON object")
    schema = receipt.get("schema")
    if isinstance(schema, bool) or schema != SCHEMA:
        raise ValueError(f"{label} has an unsupported schema")
    if receipt.get("artifact") != artifact:
        raise ValueError(f"{label} names the wrong artifact")
    if receipt.get("signed") is not True:
        raise ValueError(f"{label} is not signed")
    if receipt.get("status") != "Valid":
        raise ValueError(f"{label} does not report a valid Authenticode status")
    digest = _validate_sha256(receipt.get("sha256"), f"{label} sha256")
    expected = _validate_sha256(expected_sha256, f"{artifact} expected sha256")
    if digest != expected:
        raise ValueError(f"{label} SHA-256 does not match the assembled artifact")

    subject = receipt.get("publisher_subject")
    if not isinstance(subject, str) or not subject.strip():
        raise ValueError(f"{label} has no publisher subject")
    matching = [
        publisher for publisher in trust["publishers"] if publisher["subject"] == subject
    ]
    if not matching:
        raise ValueError(f"{label} has an unexpected publisher subject: {subject}")

    ekus = receipt.get("ekus")
    if not isinstance(ekus, list) or any(
        not isinstance(oid, str) or not OID_PATTERN.fullmatch(oid) for oid in ekus
    ):
        raise ValueError(f"{label} has an invalid EKU list")
    if CODE_SIGNING_EKU not in ekus:
        raise ValueError(f"{label} is missing the code signing EKU")
    if not any(
        publisher["identity"] is None or publisher["identity"] in ekus
        for publisher in matching
    ):
        raise ValueError(f"{label} is missing the required publisher profile EKU")

    timestamp = receipt.get("timestamp")
    if (
        not isinstance(timestamp, dict)
        or timestamp.get("present") is not True
        or timestamp.get("rfc3161") is not True
        or not isinstance(timestamp.get("subject"), str)
        or not timestamp["subject"].strip()
    ):
        raise ValueError(f"{label} is missing a verified RFC 3161 timestamp")

    if not isinstance(version, str) or not VERSION_PATTERN.fullmatch(version):
        raise ValueError(f"{label} requires a valid release version")
    version_info = receipt.get("version_info")
    if not isinstance(version_info, dict):
        raise ValueError(f"{label} is missing VersionInfo")
    if version_info.get("product_name") != "Work Time":
        raise ValueError(f"{label} has the wrong ProductName")
    if version_info.get("product_version") != version:
        raise ValueError(f"{label} has the wrong ProductVersion")
    expected_original = (
        f"WorkTime-{version}-windows-x64-setup.exe"
        if artifact == "setup"
        else "work-time.exe"
    )
    if version_info.get("original_filename") != expected_original:
        raise ValueError(f"{label} has the wrong OriginalFilename")
    return receipt


def read_receipt(path, *, artifact, trust, expected_sha256, version=None):
    data = _read_json(path, f"Windows {artifact} signature receipt")
    return validate_receipt(
        data,
        artifact=artifact,
        trust=trust,
        expected_sha256=expected_sha256,
        version=version,
        path=path,
    )


def status_payload(trust, settings, *, release_version=""):
    if release_version and not VERSION_PATTERN.fullmatch(release_version):
        raise ValueError(f"Invalid release version: {release_version!r}")
    required_timestamp = require_timestamp_url(
        settings, signing_configured=trust["configured"]
    )
    signpath = require_signpath_config(settings, trust_configured=trust["configured"])
    return {
        "configured": trust["configured"],
        "publishers": len(trust["publishers"]),
        "provider": settings["provider"],
        "timestamp_url": required_timestamp or "",
        "release_version": release_version,
        "signpath": signpath or dict.fromkeys(SIGNPATH_KEYS, ""),
    }


def github_output_lines(payload):
    lines = [
        f"configured={'true' if payload['configured'] else 'false'}",
        f"provider={payload['provider']}",
        f"release_version={payload['release_version']}",
    ]
    for key in SIGNPATH_KEYS:
        lines.append(f"signpath_{key}={payload['signpath'][key]}")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=["status"])
    parser.add_argument("--trust", default=None)
    parser.add_argument("--settings", default=None)
    parser.add_argument("--format", choices=["json", "github-output"], default="json")
    parser.add_argument("--release-version", default="")
    args = parser.parse_args()
    trust = load_trust(args.trust)
    settings = load_signing_settings(args.settings)
    payload = status_payload(
        trust, settings, release_version=args.release_version or ""
    )
    if args.format == "github-output":
        print(github_output_lines(payload), end="")
    else:
        print(json.dumps(payload))


if __name__ == "__main__":
    main()
