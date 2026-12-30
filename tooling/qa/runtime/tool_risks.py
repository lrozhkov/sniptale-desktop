"""Verify the time-limited local decision against the exact Python pin and live findings."""

from __future__ import annotations

import json
import re
import urllib.request
from datetime import UTC, date, datetime
from http.client import HTTPException
from typing import Any

from .advisories import AdvisoryError, ApprovedRedirects, unique_object
from .repository import ROOT

REGISTRY = ROOT / "tooling/configs/qa/exception-registry.json"
LOCK = ROOT / "tooling/configs/qa/toolchain-lock.json"
RELEASES = "https://www.python.org/api/v2/downloads/release/"
FINDINGS = ("PSF-2026-54", "PSF-2026-56")
VERSION = "3.15.3"
DECISION = date(2026, 12, 29)
DEADLINE = date(2027, 2, 3)
MAXIMUM = 2 * 1024 * 1024


def check_window(now: datetime) -> None:
    if not DECISION <= now.astimezone(UTC).date() < DEADLINE:
        raise AdvisoryError("Python decision expired or outside its UTC review window. Review both advisories.")


def registered(registry: dict[str, Any], catalog: dict[str, Any], lock: dict[str, Any]) -> dict[str, Any] | None:
    entries = registry.get("acceptedToolRisks")
    if type(registry.get("schemaVersion")) is not int or registry["schemaVersion"] != 1:
        raise AdvisoryError("invalid tool risk registry version")
    if entries == []:
        return None
    if not isinstance(entries, list) or len(entries) != 1 or not isinstance(entries[0], dict):
        raise AdvisoryError("expected one exact Python risk decision or an empty list")
    entry = entries[0]
    prose = {"owner", "rationale", "risk", "removalCondition", "targetAction"}
    fields = {
        "id",
        "tool",
        "version",
        "sourceCommit",
        "windowsSha256",
        "linuxX64Sha256",
        "advisorySha256",
        "reviewBy",
        "proofReferences",
    }
    if set(entry) != prose | fields or any(not isinstance(entry[k], str) or not entry[k].strip() for k in prose):
        raise AdvisoryError("incomplete or unexpected Python risk metadata")
    if (
        entry["id"] != "local-cpython-3.15.3-2026-12"
        or entry["tool"] != "python"
        or entry["version"] != VERSION
        or not isinstance(entry["sourceCommit"], str)
        or not re.fullmatch("[0-9a-f]{40}", entry["sourceCommit"])
    ):
        raise AdvisoryError("unapproved tool, version or release commit in risk registry")
    hashes = entry["advisorySha256"]
    if not isinstance(hashes, dict) or set(hashes) != set(FINDINGS):
        raise AdvisoryError("expected exactly the two reviewed PSF findings")
    for value in [*hashes.values(), entry["windowsSha256"], entry["linuxX64Sha256"]]:
        if not isinstance(value, str) or not re.fullmatch("[0-9a-f]{64}", value):
            raise AdvisoryError("invalid tool risk fingerprint")
    sources = [f"https://github.com/psf/advisory-database/blob/main/advisories/python/{key}.json" for key in FINDINGS]
    if entry["proofReferences"] != [*sources, RELEASES, "https://peps.python.org/pep-0790/"]:
        raise AdvisoryError("missing or unexpected Python risk evidence")
    if (
        catalog["python"]["version"] != VERSION
        or lock["python"]["version"] != VERSION
        or catalog["python"]["windowsEmbeddableSha256"] != entry["windowsSha256"]
        or lock["python"]["windows"]["sha256"] != entry["windowsSha256"]
        or lock["python"]["linuxX64"]["sha256"] != entry["linuxX64Sha256"]
    ):
        raise AdvisoryError("Python pin changed. Remove the old decision and run the strict audit.")
    if entry["reviewBy"] != DEADLINE.isoformat():
        raise AdvisoryError("unexpected Python decision deadline")
    return entry


def published_releases() -> bytes:
    request = urllib.request.Request(
        RELEASES, headers={"Cache-Control": "no-cache", "User-Agent": "SniptaleEnvironmentAudit/1"}
    )
    opener = urllib.request.build_opener(ApprovedRedirects(RELEASES))
    try:
        with opener.open(request, timeout=25) as response:
            if (
                response.status != 200
                or response.geturl() != RELEASES
                or response.headers.get_content_type() != "application/json"
                or response.headers.get("Content-Range") is not None
                or response.headers.get("Link") is not None
            ):
                raise AdvisoryError("incomplete or unexpected python.org release response")
            data = response.read(MAXIMUM + 1)
            lengths = response.headers.get_all("Content-Length")
            if lengths and lengths != [str(len(data))]:
                raise AdvisoryError("inconsistent python.org response length")
            return data
    except (OSError, HTTPException) as exc:
        raise AdvisoryError("python.org release feed unavailable. Retry the audit.") from exc


def check_releases(data: bytes) -> None:
    if len(data) > MAXIMUM:
        raise AdvisoryError("oversized python.org release feed")
    try:
        rows = json.loads(data, object_pairs_hook=unique_object)
    except (UnicodeError, RecursionError, json.JSONDecodeError) as exc:
        raise AdvisoryError("invalid python.org release feed") from exc
    if not isinstance(rows, list):
        raise AdvisoryError("expected the complete python.org release list")
    stable: dict[int, dict[str, Any]] = {}
    for row in rows:
        if not isinstance(row, dict) or not isinstance(row.get("name"), str) or not row["name"].strip():
            raise AdvisoryError("missing python.org release identity")
        name = row["name"]
        if not name.startswith("Python 3.15."):
            continue
        if type(row.get("is_published")) is not bool or type(row.get("pre_release")) is not bool:
            raise AdvisoryError("incomplete Python 3.15 publication status")
        if not row["is_published"]:
            continue
        if row["pre_release"]:
            if re.fullmatch(r"Python 3\.15\.[0-9]+", name):
                raise AdvisoryError("contradictory Python patch publication status")
            continue
        match = re.fullmatch(r"Python 3\.15\.(0|[1-9][0-9]*)", name)
        if not match or int(match[1]) in stable:
            raise AdvisoryError("ambiguous stable Python 3.15 release")
        stable[int(match[1])] = row
    if stable and max(stable) > 3:
        raise AdvisoryError(
            f"Python 3.15.{max(stable)} is available. Review fixes, update Python and remove the decision."
        )
    if set(stable) != {0, 1, 2, 3} or any(row.get("is_latest") is not (n == 3) for n, row in stable.items()):
        raise AdvisoryError("cannot confirm the latest Python 3.15 patch. Review the official release feed.")
    if stable[3].get("release_date") != "2026-12-08T15:34:24Z":
        raise AdvisoryError("Python 3.15.3 publication metadata changed. Review the pin.")


def check_findings(entry: dict[str, Any], tools: list[dict[str, Any]]) -> None:
    python = next((item for item in tools if item["tool"] == "python"), None)
    if (
        not python
        or python["version"] != entry["version"]
        or python["provider"] != "cpython"
        or python.get("sourceCommit") != entry["sourceCommit"]
    ):
        raise AdvisoryError("Python release identity or advisory coverage changed. Review the pin.")
    actual = set(python["advisories"])
    if actual != set(FINDINGS):
        added = ",".join(sorted(actual.difference(FINDINGS))) or "none"
        missing = ",".join(sorted(set(FINDINGS) - actual)) or "none"
        raise AdvisoryError(f"Python findings changed. New IDs {added}. Missing IDs {missing}. Review the decision.")
    if python.get("advisorySha256") != entry["advisorySha256"]:
        raise AdvisoryError("Python advisory content or fix information changed. Review both advisories.")
