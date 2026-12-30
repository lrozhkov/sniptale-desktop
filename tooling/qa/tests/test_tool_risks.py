from __future__ import annotations

import contextlib
import io
import json
import tempfile
import unittest
from datetime import UTC, datetime, timedelta
from email.message import Message
from http.client import IncompleteRead
from pathlib import Path
from unittest import mock

from tooling.qa.rules import verify_tooling
from tooling.qa.runtime import environment_audit as audit
from tooling.qa.runtime import tool_risks as risks
from tooling.qa.runtime.advisories import AdvisoryError, cpython_query

NOW = datetime(2026, 12, 29, tzinfo=UTC)
CUTOFF = datetime(2027, 2, 3, tzinfo=UTC)
IDS = ["PSF-2026-54", "PSF-2026-56"]


def release(patch: int) -> dict:
    return {
        "name": f"Python 3.15.{patch}",
        "is_published": True,
        "pre_release": False,
        "is_latest": patch == 3,
        "release_date": "2026-12-08T15:34:24Z",
    }


class ToolRiskTests(unittest.TestCase):
    def setUp(self) -> None:
        self.catalog = {"python": {"version": "3.15.3", "windowsEmbeddableSha256": "b" * 64}}
        self.lock = {"python": {"version": "3.15.3", "windows": {"sha256": "b" * 64}, "linuxX64": {"sha256": "c" * 64}}}
        self.records = [{"id": name, "affected": [{"version": "3.15.3"}]} for name in IDS]
        self.python = audit.audit_tool("python", "3.15.3", {"provider": "cpython"}, self.fetch)
        self.entry = {
            "id": "local-cpython-3.15.3-2026-12",
            "tool": "python",
            "version": "3.15.3",
            "sourceCommit": "a" * 40,
            "windowsSha256": "b" * 64,
            "linuxX64Sha256": "c" * 64,
            "advisorySha256": self.python["advisorySha256"],
            "reviewBy": "2027-02-03",
            "owner": "fixture",
            "risk": "fixture",
            "rationale": "fixture",
            "removalCondition": "fixture",
            "targetAction": "fixture",
            "proofReferences": [
                *[f"https://github.com/psf/advisory-database/blob/main/advisories/python/{key}.json" for key in IDS],
                risks.RELEASES,
                "https://peps.python.org/pep-0790/",
            ],
        }
        self.registry = {"schemaVersion": 1, "acceptedToolRisks": [self.entry]}
        self.rows = [release(patch) for patch in range(4)]

    def fetch(self, url, payload):
        if url.endswith("/tags/v3.15.3"):
            return {"object": {"type": "commit", "sha": "a" * 40}}
        self.assertEqual(payload, {"commit": "a" * 40})
        return {"vulns": self.records}

    def test_expiry_warns_in_unrelated_scope_and_malformed_decisions_still_fail(self):
        registry = {**self.registry, "technicalDebt": [], "exceptions": []}
        errors: list[str] = []
        output = io.StringIO()
        with (
            mock.patch.object(verify_tooling, "datetime") as clock,
            mock.patch.object(verify_tooling, "REGISTRY") as source,
            mock.patch.object(verify_tooling, "TOOL_VERSIONS") as catalog,
            mock.patch.object(risks, "LOCK") as lock,
            contextlib.redirect_stdout(output),
        ):
            clock.now.return_value = CUTOFF
            source.read_bytes.return_value = json.dumps(registry).encode()
            catalog.read_bytes.return_value = json.dumps(self.catalog).encode()
            lock.read_bytes.return_value = json.dumps(self.lock).encode()
            verify_tooling.validate_registry(errors)
            self.assertEqual(errors, [])
            self.assertIn("expired", output.getvalue())
            self.entry["reviewBy"] = "2027-02-04"
            source.read_bytes.return_value = json.dumps(registry).encode()
            verify_tooling.validate_registry(errors)
            self.assertTrue(any("acceptedToolRisks" in error for error in errors))

    def test_decision_is_exact_and_expires_at_utc_midnight(self):
        def read(now=NOW):
            decision = risks.registered(self.registry, self.catalog, self.lock)
            if decision:
                risks.check_window(now)
            return decision

        self.assertEqual(read(), self.entry)
        self.assertEqual(read(CUTOFF - timedelta(microseconds=1)), self.entry)
        for when in (NOW - timedelta(seconds=1), CUTOFF):
            with self.assertRaisesRegex(AdvisoryError, "UTC"):
                read(when)
        for field, value in (
            ("owner", " "),
            ("extra", True),
            ("tool", "other"),
            ("version", "3.15.4"),
            ("reviewBy", "2027-02-04"),
            ("proofReferences", []),
            ("advisorySha256", {IDS[0]: "a" * 64}),
            ("sourceCommit", "?"),
        ):
            with (
                self.subTest(field=field),
                mock.patch.dict(self.entry, {field: value}),
                self.assertRaises(AdvisoryError),
            ):
                read()
        for value in (None, [self.entry, self.entry], [False]):
            with mock.patch.dict(self.registry, acceptedToolRisks=value), self.assertRaises(AdvisoryError):
                read()
        for pin in (self.catalog["python"], self.lock["python"]):
            with mock.patch.dict(pin, version="3.15.4"), self.assertRaisesRegex(AdvisoryError, "pin changed"):
                read()
        for platform in ("linuxX64", "windows"):
            with mock.patch.dict(self.lock["python"][platform], sha256="d" * 64), self.assertRaises(AdvisoryError):
                read()
        with mock.patch.dict(self.registry, acceptedToolRisks=[]):
            self.assertIsNone(read())

    def test_canonical_records_ignore_key_order_but_never_changed_advisories(self):
        self.records = [dict(reversed(item.items())) for item in reversed(self.records)]
        _, hashes = cpython_query("3.15.3", self.fetch)
        self.assertEqual(hashes, self.entry["advisorySha256"])
        for change in (
            {"provider": "unavailable"},
            {"sourceCommit": "e" * 40},
            {"advisories": []},
            {"advisories": IDS[:1]},
            {"advisories": [*IDS, "PSF-2026-57"]},
        ):
            with self.assertRaises(AdvisoryError):
                risks.check_findings(self.entry, [{**self.python, **change}])
        self.records[0]["affected"] = [{"fixed": "3.15.4"}]
        changed = audit.audit_tool("python", "3.15.3", {"provider": "cpython"}, self.fetch)
        with self.assertRaisesRegex(AdvisoryError, "fix information"):
            risks.check_findings(self.entry, [changed])
        self.records.append(self.records[0])
        with self.assertRaisesRegex(AdvisoryError, "duplicate"):
            cpython_query("3.15.3", self.fetch)

    def test_release_list_requires_complete_stable_branch(self):
        candidate = {**release(4), "name": "Python 3.15.4rc1", "pre_release": True}
        risks.check_releases(json.dumps([*self.rows, candidate]).encode())
        for data in (
            b"{}",
            b"[",
            b'[{"name":"Python 3.15.4","name":"other"}]',
            b"x" * (risks.MAXIMUM + 1),
            *[
                json.dumps(rows).encode()
                for rows in (
                    self.rows[1:],
                    self.rows[:-1],
                    [*self.rows, release(0)],
                    [*self.rows, {**release(4), "pre_release": True}],
                    [*self.rows, {"name": "Python 3.15.4"}],
                    [*self.rows, None],
                    [*self.rows[:-1], {**release(3), "is_latest": 1}],
                    [*self.rows[:-1], {**release(3), "release_date": "changed"}],
                )
            ],
        ):
            with self.assertRaises(AdvisoryError):
                risks.check_releases(data)
        for patch in (4, 5):
            with self.assertRaisesRegex(AdvisoryError, "update Python"):
                risks.check_releases(json.dumps([*self.rows, release(patch)]).encode())

    def test_transport_refuses_partial_publication_data(self):
        with mock.patch.object(risks.urllib.request, "build_opener") as build:
            stream = build.return_value.open.return_value.__enter__.return_value
            stream.geturl.return_value = risks.RELEASES
            stream.status = 200
            stream.headers = Message()
            stream.headers["Content-Type"] = "application/json"
            stream.read.return_value = b"[]"
            self.assertEqual(risks.published_releases(), b"[]")
            for key, value in (
                ("Link", "next"),
                ("Content-Range", "bytes 0-1/4"),
                ("Content-Length", "30"),
            ):
                stream.headers[key] = value
                with self.assertRaises(AdvisoryError):
                    risks.published_releases()
                del stream.headers[key]
            stream.read.side_effect = IncompleteRead(b"[]")
            with self.assertRaisesRegex(AdvisoryError, "unavailable"):
                risks.published_releases()

    def test_local_and_strict_results_and_failed_retry_replace_each_other(self):
        with tempfile.TemporaryDirectory() as directory, contextlib.ExitStack() as stack:
            root = Path(directory)
            for name, value in (("registry", self.registry), ("lock", self.lock), ("catalog", self.catalog)):
                path = root / name
                path.write_text(json.dumps(value))
                stack.enter_context(mock.patch.object(audit if name == "catalog" else risks, name.upper(), path))
            clock = stack.enter_context(mock.patch.object(audit, "datetime"))
            clock.now.return_value = NOW
            tools = [self.python]
            stack.enter_context(
                mock.patch.object(audit, "audit", side_effect=lambda *_: {"result": "fail", "tools": tools})
            )
            deps = stack.enter_context(mock.patch.object(audit.tool_dependencies, "audit", return_value=[]))
            feed = stack.enter_context(mock.patch.object(risks, "published_releases"))
            feed.return_value = json.dumps(self.rows).encode()
            output = root / "report.json"

            def run(expected, local=True):
                args = ["audit", "--output", str(output)]
                if local:
                    args.append("--local-dependencies")
                log = io.StringIO()
                with mock.patch("sys.argv", args), contextlib.redirect_stdout(log), contextlib.redirect_stderr(log):
                    self.assertEqual(audit.main(), 0 if expected == "pass-with-accepted-risks" else 1)
                report = json.loads(output.read_text())
                self.assertEqual(report["result"], expected)
                self.assertEqual(report["tools"][0]["advisories"], IDS)
                self.assertIn("VULNERABLE python 3.15.3 " + ",".join(IDS), log.getvalue())
                return report["toolRiskReview"]

            self.assertEqual(run("fail", local=False)["status"], "blocked-for-release")
            self.assertEqual(run("pass-with-accepted-risks")["status"], "accepted-for-development")
            feed.side_effect = AdvisoryError("offline")
            self.assertEqual(run("fail")["reason"], "offline")
            feed.side_effect = None
            self.assertEqual(run("pass-with-accepted-risks")["decision"], self.entry)
            self.assertEqual(feed.call_count, 4)
            other = {"version": "1.0.0", "advisories": [IDS[0]]}
            tools.append({**other, "tool": "rust", "coverage": "direct-version-query"})
            run("fail")
            tools.pop()
            deps.return_value = [{**other, "package": "example"}]
            run("fail")
            deps.return_value = []
            feed.return_value = json.dumps([*self.rows, release(4)]).encode()
            self.assertIn("update Python", run("fail")["reason"])
            feed.return_value = json.dumps(self.rows).encode()
            clock.now.side_effect = [NOW, NOW, CUTOFF]
            self.assertIn("UTC", run("fail")["reason"])
