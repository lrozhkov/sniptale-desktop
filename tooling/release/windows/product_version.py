"""Synchronize the numeric MSI version and verify its checked-in projections."""

from __future__ import annotations

import argparse
import json
import re
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
COMPONENT = r"(?:0|[1-9][0-9]{0,4})"
TRIPLET = rf"{COMPONENT}\.{COMPONENT}\.{COMPONENT}"
MANIFEST = "resources/windows/sniptale-native-agent.manifest"
FILES = (
    "Cargo.toml",
    "Cargo.lock",
    "deny.toml",
    "ui/package.json",
    "ui/package-lock.json",
    MANIFEST,
)


def numeric(value: str) -> tuple[int, int, int]:
    if not re.fullmatch(TRIPLET, value):
        raise ValueError("expected numeric X.Y.Z")
    major, minor, patch = (int(part) for part in value.split("."))
    if major > 255 or minor > 255 or patch > 65535 or value == "0.0.0":
        raise ValueError("version outside MSI range")
    return major, minor, patch


def check_advance(version: str, tags: list[str]) -> None:
    candidate = numeric(version)
    for tag in tags:
        match = re.fullmatch(r"v([0-9]+\.[0-9]+\.[0-9]+)(?:[-+].+)?", tag)
        if match and numeric(match[1]) >= candidate:
            raise ValueError("MSI ProductVersion must exceed all previous releases")


def render(inputs: dict[str, str], version: str) -> dict[str, str]:
    cargo = tomllib.loads(inputs["Cargo.toml"])["package"]
    current = cargo["version"]
    numeric(current)
    numeric(version)
    if cargo["name"] != "sniptale-native-agent":
        raise ValueError("unexpected Cargo product")
    output = inputs.copy()

    def replace(name: str, prefix: str, suffix: str) -> None:
        pattern = re.compile(f"({prefix}){re.escape(current)}({suffix})", re.MULTILINE)
        result, count = pattern.subn(lambda m: m[1] + version + m[2], output[name])
        if count != 1:
            raise ValueError(f"{name} must match Cargo.toml exactly once")
        output[name] = result

    owner = r'^name = "sniptale-native-agent"\nversion = "'
    replace("Cargo.toml", owner, '"$')
    replace("Cargo.lock", owner, '"$')
    replace("deny.toml", owner + "=", '"$')
    replace(MANIFEST, r'<assemblyIdentity version="', r'\.0"')
    # Keep the private UI package's prerelease suffix. Only the release tag sets the EXE stage.
    ui = json.loads(inputs["ui/package.json"])["version"]
    if not isinstance(ui, str):
        raise ValueError("invalid desktop UI version")
    suffix = ui[len(current) :]
    if not ui.startswith(current) or not re.fullmatch(r"(?:-[a-z]+\.[1-9][0-9]*)?", suffix):
        raise ValueError("desktop UI version differs from Cargo.toml")
    ending = re.escape(suffix) + '",$'
    for name in ("ui/package.json", "ui/package-lock.json"):
        document = json.loads(inputs[name])
        if document["version"] != ui:
            raise ValueError("desktop UI lock version mismatch")
        document["version"] = version + suffix
        replace(name, r'^  "version": "', ending)
        if name == "ui/package-lock.json":
            package = document["packages"][""]
            if package["version"] != ui:
                raise ValueError("desktop UI lock root mismatch")
            package["version"] = version + suffix
            replace(name, r'^    "": \{\n      "name": "@sniptale/desktop-ui",\n      "version": "', ending)
        if json.loads(output[name]) != document:
            raise ValueError(f"unexpected change in {name}")
    return output


def synchronize(root: Path, version: str | None = None) -> str:
    paths = {name: root / name for name in FILES}
    if any(path.is_symlink() or not path.is_file() for path in paths.values()):
        raise ValueError("version inputs must be regular files")
    before = {name: path.read_bytes() for name, path in paths.items()}
    texts = {name: data.decode().replace("\r\n", "\n") for name, data in before.items()}
    current = tomllib.loads(texts["Cargo.toml"])["package"]["version"]
    target = current if version is None else version
    if numeric(target) < numeric(current):
        raise ValueError("cannot lower MSI ProductVersion")
    updated = render(texts, target)
    if current == target:
        return current
    render(updated, target)
    touched: list[str] = []
    try:
        for name, path in paths.items():
            if path.read_bytes() != before[name]:
                raise ValueError(f"{name} changed during preparation")
            data = updated[name].encode()
            if b"\r\n" in before[name]:
                data = data.replace(b"\n", b"\r\n")
            touched.append(name)
            path.write_bytes(data)
    except (OSError, ValueError) as error:
        restore(paths, before, touched, error)
        raise
    return target


def restore(paths: dict[str, Path], before: dict[str, bytes], touched: list[str], cause: Exception) -> None:
    failed = []
    for name in reversed(touched):
        try:
            paths[name].write_bytes(before[name])
        except OSError:
            failed.append(name)
    if failed:
        raise OSError("could not restore " + ", ".join(failed)) from cause


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", nargs="?", help="New X.Y.Z. Omit to check the current version.")
    print(synchronize(ROOT, parser.parse_args().version))
