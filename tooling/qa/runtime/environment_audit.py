"""Audit cataloged build tools without compiling the application or starting a VM."""

from __future__ import annotations

import argparse
import hashlib
import re
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, UTC
from http.client import HTTPException
from pathlib import Path
from typing import Any

from . import tool_dependencies, tool_risks
from .advisories import (
    AdvisoryError,
    Fetch,
    cpython_query,
    decode,
    nvd_query,
    osv_queries,
    request_json,
)
from .repository import ROOT
from .storage import atomic_write_json

POLICY = ROOT / "tooling/configs/qa/environment-audit.json"
CATALOG = ROOT / "tooling/configs/qa/tool-versions.json"


def catalog_tools(value: dict[str, Any], *, historical: bool = False) -> dict[str, str]:
    tools = {
        "rust": value["rust"]["channel"],
        "wix": value["windows"]["wix"],
    }
    if not historical or "python" in value:
        tools["python"] = value["python"]["version"]
    if not historical or "browserAutomation" in value:
        tools["node"] = value["browserAutomation"]["node"]
        tools["playwright-core"] = value["browserAutomation"]["playwrightCore"]
    if not historical or "sdkPackage" in value["windows"]:
        tools["windows-sdk"] = value["windows"]["sdkPackage"]
    # Retain removed-tool identities when comparing an older security baseline.
    if historical and "uiAutomation" in value["windows"]:
        tools["flaui-core"] = value["windows"]["uiAutomation"]
        tools["flaui-uia2"] = value["windows"]["uiAutomation"]
    inventories = [
        value["cargoSubcommands"],
        {name: item["version"] for name, item in value["externalTools"].items()},
        value.get("githubActions", {}) if historical else value["githubActions"],
        {name: item["version"] for name, item in value.get("scriptTools", {}).items()},
    ]
    for inventory in inventories:
        if set(inventory) & set(tools):
            raise AdvisoryError("catalog tool names collide across inventories")
        tools.update(inventory)
    if any(
        not isinstance(version, str) or re.fullmatch(r"v?[0-9]+(?:\.[0-9]+){2,3}", version) is None
        for version in tools.values()
    ):
        raise AdvisoryError("tool audit requires exact stable catalog versions")
    return tools


def audit_tool(name: str, version: str, policy: dict[str, Any], fetch: Fetch) -> dict[str, Any]:
    provider = policy.get("provider")
    result: dict[str, Any] = {"tool": name, "version": version, "provider": provider}
    if provider == "unavailable":
        if (
            set(policy) != {"provider", "reason", "reviewSource"}
            or not isinstance(policy["reason"], str)
            or not policy["reason"].strip()
        ):
            raise AdvisoryError("uncovered tool requires an explicit coverage reason")
        return {
            **result,
            "coverage": "manual-review-required",
            "reason": policy["reason"],
            "advisories": [],
        }
    if provider == "cpython":
        if name != "python" or set(policy) != {"provider"}:
            raise AdvisoryError("invalid CPython advisory policy")
        commit, fingerprints = cpython_query(version, fetch)
        result.update(sourceCommit=commit, advisorySha256=fingerprints)
        findings = sorted(fingerprints)
    elif provider == "osv":
        if set(policy) != {"provider", "ecosystem", "package"}:
            raise AdvisoryError("invalid OSV tool policy")
        selected = "v" + version.lstrip("v") if policy["ecosystem"] == "Go" else version.lstrip("v")
        query = {
            "package": {"ecosystem": policy["ecosystem"], "name": policy["package"]},
            "version": selected,
        }
        findings = osv_queries([query], fetch)[0]
    elif provider == "nvd":
        if set(policy) != {"provider", "vendor", "product"}:
            raise AdvisoryError("invalid NVD tool policy")
        findings = nvd_query(policy["vendor"], policy["product"], version, fetch)
    else:
        raise AdvisoryError("tool has no declared advisory coverage")
    return {**result, "coverage": "direct-version-query", "advisories": findings}


def audit(catalog: dict[str, Any], policy: dict[str, Any], fetch: Fetch = request_json) -> dict[str, Any]:
    tools = catalog_tools(catalog)
    if policy.get("schemaVersion") != 1 or set(policy) != {
        "schemaVersion",
        "coverageLimit",
        "tools",
        "platformGaps",
    }:
        raise AdvisoryError("invalid environment audit policy")
    if set(tools) != set(policy["tools"]):
        raise AdvisoryError("every cataloged tool requires exactly one coverage declaration")
    # NVD's unauthenticated service permits five requests per thirty seconds.
    nvd = [(name, version) for name, version in tools.items() if policy["tools"][name].get("provider") == "nvd"]
    other = [(name, version) for name, version in tools.items() if policy["tools"][name].get("provider") != "nvd"]

    def check(item: tuple[str, str]) -> dict[str, Any]:
        name, version = item
        try:
            return audit_tool(name, version, policy["tools"][name], fetch)
        except AdvisoryError as exc:
            raise AdvisoryError(f"{name}: {exc}") from exc

    with ThreadPoolExecutor(max_workers=4) as pool:
        pending = [pool.submit(check, item) for item in other]
        results = [check(item) for item in nvd]
        results.extend(task.result() for task in pending)
    results.sort(key=lambda item: item["tool"])
    return {
        "schemaVersion": 1,
        "checkedAt": datetime.now(UTC).isoformat(),
        "result": "fail" if any(item["advisories"] for item in results) else "pass",
        "coverageLimit": policy["coverageLimit"],
        "tools": results,
        "platformGaps": policy["platformGaps"],
    }


def apply_risk_policy(report: dict[str, Any], catalog: dict[str, Any], *, local: bool) -> None:
    tools = report["tools"]
    dependencies = report["dependencies"]
    other = any(item["advisories"] for item in tools if item["tool"] != "python")
    other |= any(item["advisories"] for item in dependencies)
    if other:
        report["result"] = "fail"
    registry = decode(tool_risks.REGISTRY.read_bytes())
    lock = decode(tool_risks.LOCK.read_bytes())
    entry = tool_risks.registered(registry, catalog, lock)
    if entry is None:
        report["toolRiskReview"] = {"status": "none"}
        return
    review = {
        "status": "pending",
        "decision": entry,
        "releaseSource": tool_risks.RELEASES,
    }
    report["toolRiskReview"] = review
    tool_risks.check_window(datetime.now(UTC))
    tool_risks.check_releases(tool_risks.published_releases())
    tool_risks.check_findings(entry, tools)
    # A slow response must not carry a decision across its UTC deadline.
    tool_risks.check_window(datetime.now(UTC))
    review["status"] = "accepted-for-development" if local else "blocked-for-release"
    report["result"] = "pass-with-accepted-risks" if local and not other else "fail"


def collect(local: bool) -> dict[str, Any]:
    report: dict[str, Any] = {
        "schemaVersion": 1,
        "checkedAt": datetime.now(UTC).isoformat(),
        "mode": "local-dependencies" if local else "default",
    }
    try:
        catalog_bytes = CATALOG.read_bytes()
        catalog = decode(catalog_bytes)
        report["catalogSha256"] = hashlib.sha256(catalog_bytes).hexdigest()
        report.update(audit(catalog, decode(POLICY.read_bytes())))
        report["dependencies"] = tool_dependencies.audit()
        apply_risk_policy(report, catalog, local=local)
    except (OSError, ValueError, KeyError, TypeError, HTTPException, AttributeError) as exc:
        report["result"] = "fail"
        review = report.setdefault("toolRiskReview", {})
        review["status"] = "review-required"
        review["reason"] = str(exc) if isinstance(exc, AdvisoryError) else "Cannot verify the audit inputs or sources."
    return report


def print_report(report: dict[str, Any]) -> None:
    for item in report.get("tools", []):
        state = (
            "UNCOVERED"
            if item["coverage"] == "manual-review-required"
            else "VULNERABLE"
            if item["advisories"]
            else "CHECKED"
        )
        print(f"{state} {item['tool']} {item['version']} " + ",".join(item["advisories"]))
    for dependency in report.get("dependencies", []):
        if dependency["advisories"]:
            print(
                "VULNERABLE dependency "
                + dependency["package"]
                + " "
                + dependency["version"]
                + " "
                + ",".join(dependency["advisories"])
            )
    if "dependencies" in report:
        print(f"CHECKED {len(report['dependencies'])} locked checking dependencies")
    for gap in report.get("platformGaps", []):
        print("PLATFORM GAP " + gap)
    review = report["toolRiskReview"]
    if "decision" in review:
        entry = review["decision"]
        ids = ",".join(sorted(entry["advisorySha256"]))
        print(f"REGISTERED python {entry['version']} {ids} {review['status']} review due {entry['reviewBy']} 00:00 UTC")
    if "reason" in review:
        print("FAIL environment audit: " + review["reason"], file=sys.stderr)
    elif report["result"] == "fail":
        print("ACTION Resolve the blocking advisories and run the strict audit.", file=sys.stderr)
    print(f"Environment audit {report['mode']} {report['result']}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--local-dependencies", action="store_true")
    args = parser.parse_args()
    report = collect(args.local_dependencies)
    print_report(report)
    try:
        if args.output is None:
            filename = "environment-audit-local.json" if args.local_dependencies else "environment-audit.json"
            atomic_write_json(ROOT / ".tmp/qa" / filename, report)
        else:
            # Keep the permissions of a caller-supplied output directory.
            args.output.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.TemporaryDirectory(dir=args.output.parent) as temp:
                staged = Path(temp) / "report.json"
                atomic_write_json(staged, report)
                staged.replace(args.output)
    except OSError:
        print("FAIL cannot write the environment audit report", file=sys.stderr)
        return 1
    return 0 if report["result"] in {"pass", "pass-with-accepted-risks"} else 1


if __name__ == "__main__":
    raise SystemExit(main())
