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
    if not isinstance(data, dict) or set(data) != {"schema", "timestamp_url"}:
        raise ValueError(
            "Windows signing settings require schema and timestamp_url only"
        )
    schema = data["schema"]
    if isinstance(schema, bool) or schema != SCHEMA:
        raise ValueError(f"Unsupported Windows signing settings schema: {schema!r}")
    timestamp_url = data["timestamp_url"]
    if not isinstance(timestamp_url, str):
        raise ValueError("Windows signing timestamp_url must be a string")
    if timestamp_url and not TIMESTAMP_URL_PATTERN.fullmatch(timestamp_url):
        raise ValueError(f"Invalid Windows signing timestamp_url: {timestamp_url!r}")
    return {"timestamp_url": timestamp_url}


def require_timestamp_url(settings, *, signing_configured):
    timestamp_url = settings["timestamp_url"]
    if timestamp_url:
        return timestamp_url
    if signing_configured:
        raise ValueError(
            "Windows signing is configured but windows-signing.json has no timestamp_url"
        )
    return None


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

    if artifact == "setup":
        if not isinstance(version, str) or not VERSION_PATTERN.fullmatch(version):
            raise ValueError(f"{label} requires a valid release version")
        version_info = receipt.get("version_info")
        if not isinstance(version_info, dict):
            raise ValueError(f"{label} is missing setup VersionInfo")
        if version_info.get("product_name") != "Work Time":
            raise ValueError(f"{label} has the wrong ProductName")
        if version_info.get("product_version") != version:
            raise ValueError(f"{label} has the wrong ProductVersion")
        expected_original = f"WorkTime-{version}-windows-x64-setup.exe"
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


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=["status"])
    parser.add_argument("--trust", default=None)
    parser.add_argument("--settings", default=None)
    args = parser.parse_args()
    trust = load_trust(args.trust)
    settings = load_signing_settings(args.settings)
    require_timestamp_url(settings, signing_configured=trust["configured"])
    print(
        json.dumps(
            {
                "configured": trust["configured"],
                "publishers": len(trust["publishers"]),
            }
        )
    )


if __name__ == "__main__":
    main()
