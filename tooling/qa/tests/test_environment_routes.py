"""Observe the actual wrapper choices without executing nested gates or using the network."""

from __future__ import annotations

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from tooling.qa.runtime import fast_checks
from tooling.qa.runtime.repository import ROOT

TRACE = """
SNIPTALE_QA_RUN_RECORD=fixture
SNIPTALE_QA_RUN_ID=fixture
require_command() { :; }
qa_init() { echo "record $*"; }
qa_step() { shift; echo "step $*"; }
qa_fail_if_any() { :; }
qa_write_state() { :; }
qa_assert_state() { return 0; }
qa_require_harness() { :; }
high_risk_files_changed() { return 1; }
dependency_files_changed() { return 1; }
fingerprint_worktree() { echo fixture; }
python3() { echo "$PLAN"; }
"""


class EnvironmentRoutes(unittest.TestCase):
    def trace(self, wrapper: str, *args: str, plan="scripts dependencies", status=0):
        with tempfile.TemporaryDirectory() as location:
            qa = Path(location) / "tooling/qa"
            (qa / "wrappers").mkdir(parents=True)
            (qa / "runtime").mkdir()
            (qa / "runtime/lib.sh").write_text(TRACE)
            (qa / "runtime/script-tools-env.sh").write_text("script_tools_env() { :; }\n")
            path = qa / "wrappers" / f"{wrapper}.sh"
            shutil.copyfile(ROOT / "tooling/qa/wrappers" / path.name, path)
            result = subprocess.run(
                ["bash", str(path), *args],
                env={"PATH": os.environ["PATH"], "PLAN": plan},
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, status, result.stderr)
            return result.stdout.splitlines()

    def test_scoped_dependencies_and_reused_closeout_require_a_fresh_audit(self):
        step = "step tooling/qa/wrappers/fast.sh"
        self.assertIn(step + " --local-dependencies", self.trace("checkpoint"))
        self.assertIn(step + " --release", self.trace("checkpoint", "--full"))
        self.assertIn(step, self.trace("checkpoint", plan="scripts"))
        repeat = "step tooling/qa/wrappers/environment-audit.sh --local-dependencies"
        self.assertIn(repeat, self.trace("closeout", "--no-commit"))
        self.assertNotIn(repeat, self.trace("closeout", "--no-commit", plan="scripts"))

    def test_only_development_records_can_select_the_local_decision(self):
        for mode, flags in (("local-dependencies", ["--local-dependencies"]), ("release", ["--release"])):
            local = mode == "local-dependencies"
            self.assertIn("record qa:fast blocking " + mode, self.trace("fast", *flags))
            env = {"SNIPTALE_QA_FAST_MODE": mode, "SNIPTALE_QA_RUN_LOG": "", "SNIPTALE_QA_RUN_RECORD": ""}
            with mock.patch.dict(os.environ, env), mock.patch.object(fast_checks, "run_group", return_value=0) as group:
                self.assertEqual(fast_checks.main(), 0)
                command = group.call_args.args[0][-1][1]
            args = flags if local else []
            self.assertEqual(command, ["tooling/qa/wrappers/environment-audit.sh", *args])
            trace = self.trace("environment-audit", *args)
            self.assertIn("record qa:environment-audit blocking " + (mode if local else "default"), trace)
            self.assertIn("step python3 -m tooling.qa.runtime.security_updates", trace)
            self.assertIn(" ".join(["step python3 -m tooling.qa.runtime.environment_audit", *args]), trace)
        self.assertFalse(self.trace("fast", "--local-dependencies", "--release", status=2))
        for args in (["--help"], ["--local"], ["--output", "file", "--local-dependencies"]):
            self.assertFalse(self.trace("environment-audit", *args, status=2))
