from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tooling/release/windows"))
import product_version as product  # noqa: E402 -- standalone release owner.


class ProductVersionTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        for name in (*product.FILES, "tooling/release/windows/product_version.py"):
            (self.root / name).parent.mkdir(exist_ok=True, parents=True)
            shutil.copyfile(ROOT / name, self.root / name)
        self.original = self.inputs()
        product.synchronize(self.root)

    def inputs(self) -> dict[str, bytes]:
        return {name: (self.root / name).read_bytes() for name in product.FILES}

    def test_prepare_and_check_isolated_release(self) -> None:
        command = [sys.executable, "tooling/release/windows/product_version.py"]
        target = "255.255.65535"
        for arguments in ([target], [], [target]):
            output = subprocess.check_output([*command, *arguments], cwd=self.root, text=True)
            self.assertEqual(output.strip(), target)
        current = self.inputs()
        before = tomllib.loads(self.original["Cargo.lock"].decode())
        for package in before["package"]:
            if package["name"] == "sniptale-native-agent":
                package["version"] = target
        self.assertEqual(tomllib.loads(current["Cargo.lock"].decode()), before)
        lock = json.loads(self.original["ui/package-lock.json"])
        _, separator, suffix = lock["version"].partition("-")
        lock["version"] = lock["packages"][""]["version"] = target + separator + suffix
        self.assertEqual(json.loads(current["ui/package.json"])["version"], lock["version"])
        self.assertEqual(json.loads(current["ui/package-lock.json"]), lock)
        self.assertIn(b'version="255.255.65535.0"', current[product.MANIFEST])
        self.assertIn(b'version = "=255.255.65535"', current["deny.toml"])

    def test_reject_invalid_versions_or_drift_before_writes(self) -> None:
        for value in ("0.0.0", "0.01.2", "0.2.3-alpha.1", "1.2", "1.2.3.4", "256.0.0", "1.256.0", "1.2.65536"):
            with self.subTest(value=value), self.assertRaises(ValueError):
                product.synchronize(self.root, value)
            self.assertEqual(self.original, self.inputs())
        (self.root / "deny.toml").write_text('version = "=1.2.3"')
        drift = self.inputs()
        with self.assertRaisesRegex(ValueError, "deny.toml"):
            product.synchronize(self.root, "255.255.65535")
        self.assertEqual(drift, self.inputs())

    def test_failed_write_restores_all_inputs(self) -> None:
        write = Path.write_bytes

        def fail_once(path: Path, data: bytes) -> int:
            if path.name == "package-lock.json" and data != self.original["ui/package-lock.json"]:
                raise OSError("test failure")
            return write(path, data)

        with patch.object(Path, "write_bytes", fail_once), self.assertRaisesRegex(OSError, "test failure"):
            product.synchronize(self.root, "255.255.65535")
        self.assertEqual(self.original, self.inputs())

    def test_ui_lock_suffix_drift_cannot_be_silently_overwritten(self) -> None:
        ui = json.loads(self.original["ui/package.json"])
        lock = json.loads(self.original["ui/package-lock.json"])
        base = ui["version"].partition("-")[0]
        valid = f"{base}-alpha.42"
        for versions in (
            (valid, base, valid),
            (valid, valid, base),
            (base, valid, valid),
            (f"{base}-alpha.0",) * 3,
            (f"{base}-alpha.01",) * 3,
            (f"{base}-alpha",) * 3,
            (f"{base}+sha",) * 3,
            (None,) * 3,
        ):
            ui["version"], lock["version"], lock["packages"][""]["version"] = versions
            (self.root / "ui/package.json").write_text(json.dumps(ui, indent=2))
            (self.root / "ui/package-lock.json").write_text(json.dumps(lock, indent=2))
            before = self.inputs()
            with self.subTest(versions=versions), self.assertRaises(ValueError):
                product.synchronize(self.root, "255.255.65535")
            self.assertEqual(before, self.inputs())

    def test_alpha_sequence_cannot_reuse_or_downgrade_msi(self) -> None:
        tags = ["other-tag", "v0.1.9", "v0.1.10-alpha.1", "v0.1.8-beta.2"]
        product.check_advance("0.1.11", tags)
        for candidate in ("0.1.10", "0.1.9", "0.1.1"):
            with self.assertRaisesRegex(ValueError, "must exceed"):
                product.check_advance(candidate, tags)
