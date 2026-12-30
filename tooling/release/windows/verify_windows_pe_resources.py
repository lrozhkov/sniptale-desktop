#!/usr/bin/env python3
"""Fail closed when a built Windows agent lacks its required GUI resources."""

from __future__ import annotations

import struct
import sys
import re
import tomllib
from collections.abc import Iterator
from pathlib import Path


RT_GROUP_ICON = 14
RT_VERSION = 16
RT_MANIFEST = 24
WINDOWS_GUI_SUBSYSTEM = 2


class PeResourceError(ValueError):
    """The supplied file is not the expected Windows GUI resource layout."""


def retired_product_roots() -> tuple[str, ...]:
    return (
        "scr" + "eenyx",
        "smart" + "capture",
        "ns" + "mp",
        "s" + "cx",
    )


def retired_identity_strings(path: Path, payload: bytes) -> tuple[str, ...]:
    candidates = [path.name]
    candidates.extend(match.decode("ascii") for match in re.findall(rb"[\x20-\x7e]{3,}", payload))
    candidates.extend(match.decode("utf-16le") for match in re.findall(rb"(?:[\x20-\x7e]\x00){3,}", payload))
    matches: list[str] = []
    for candidate in candidates:
        folded = candidate.casefold()
        if any(root in folded for root in retired_product_roots()):
            matches.append(candidate[:160])
    return tuple(matches)


def read_u16(payload: bytes, offset: int) -> int:
    return struct.unpack_from("<H", payload, offset)[0]


def read_u32(payload: bytes, offset: int) -> int:
    return struct.unpack_from("<I", payload, offset)[0]


def checked_slice(payload: bytes, offset: int, size: int) -> bytes:
    if offset < 0 or size < 0 or offset + size > len(payload):
        raise PeResourceError("truncated PE structure")
    return payload[offset : offset + size]


def rva_to_file_offset(sections: list[tuple[int, int, int, int]], rva: int, size: int = 1) -> int:
    for virtual_address, virtual_size, raw_offset, raw_size in sections:
        span = max(virtual_size, raw_size)
        if virtual_address <= rva < virtual_address + span:
            if rva - virtual_address + size > raw_size:
                raise PeResourceError("resource RVA has no complete file data")
            return raw_offset + (rva - virtual_address)
    raise PeResourceError("resource RVA is outside PE sections")


def directory_entries(payload: bytes, base: int, directory_offset: int) -> Iterator[tuple[int, int]]:
    offset = base + directory_offset
    checked_slice(payload, offset, 16)
    count = read_u16(payload, offset + 12) + read_u16(payload, offset + 14)
    checked_slice(payload, offset + 16, count * 8)
    for index in range(count):
        entry = offset + 16 + (index * 8)
        checked_slice(payload, entry, 8)
        name = read_u32(payload, entry)
        value = read_u32(payload, entry + 4)
        yield name, value


def directory_entry(payload: bytes, base: int, directory_offset: int, resource_id: int) -> int:
    for name, value in directory_entries(payload, base, directory_offset):
        if name == resource_id:
            return value
    raise PeResourceError(f"missing resource id {resource_id}")


def resource_data_size(payload: bytes, base: int, type_id: int, name_id: int) -> int:
    type_entry = directory_entry(payload, base, 0, type_id)
    if not type_entry & 0x8000_0000:
        raise PeResourceError(f"resource type {type_id} is not a directory")
    name_entry = directory_entry(payload, base, type_entry & 0x7FFF_FFFF, name_id)
    if not name_entry & 0x8000_0000:
        raise PeResourceError(f"resource {type_id}/{name_id} has no language directory")
    language_offset = base + (name_entry & 0x7FFF_FFFF)
    checked_slice(payload, language_offset, 24)
    language_count = read_u16(payload, language_offset + 12) + read_u16(payload, language_offset + 14)
    if language_count == 0:
        raise PeResourceError(f"resource {type_id}/{name_id} has no language entries")
    language_entry = language_offset + 16
    data_entry = read_u32(payload, language_entry + 4)
    if data_entry & 0x8000_0000:
        raise PeResourceError(f"resource {type_id}/{name_id} has an unexpected nested directory")
    data_offset = base + data_entry
    checked_slice(payload, data_offset, 16)
    size = read_u32(payload, data_offset + 4)
    if size == 0:
        raise PeResourceError(f"resource {type_id}/{name_id} is empty")
    return size


def verify_version(data: bytes, version: str) -> None:
    # VS_VERSION_INFO header, UTF-16 key and DWORD-aligned VS_FIXEDFILEINFO.
    key = "VS_VERSION_INFO\0".encode("utf-16le")
    offset = (6 + len(key) + 3) & ~3
    fields = struct.unpack("<13I", checked_slice(data, offset, 52))
    if (
        read_u16(data, 0) != len(data)
        or read_u16(data, 2) != 52
        or data[6 : 6 + len(key)] != key
        or fields[0] != 0xFEEF04BD
    ):
        raise PeResourceError("malformed VS_VERSION_INFO")
    major, minor, patch = (int(part) for part in version.split("."))
    expected = ((major << 16) | minor, patch << 16)
    if fields[2:4] != expected or fields[4:6] != expected:
        raise PeResourceError("EXE FileVersion or ProductVersion differs from Cargo.toml")


def verify_identity_resources(
    payload: bytes, sections: list[tuple[int, int, int, int]], base: int, resource_size: int, version: str
) -> None:
    # Each real directory entry occupies eight bytes. Reused/cyclic tables cannot
    # multiply traversal beyond the declared resource bytes.
    remaining = resource_size // 8

    def entries(offset: int) -> Iterator[tuple[int, int]]:
        nonlocal remaining
        if not 0 <= offset <= resource_size - 16:
            raise PeResourceError("metadata directory is outside resource bounds")
        count = read_u16(payload, base + offset + 12) + read_u16(payload, base + offset + 14)
        if offset + 16 + count * 8 > resource_size:
            raise PeResourceError("metadata directory entries exceed resource bounds")
        for entry in directory_entries(payload, base, offset):
            remaining -= 1
            if remaining < 0:
                raise PeResourceError("metadata directory traversal exceeds resource bounds")
            yield entry

    seen_version = False
    for kind, type_entry in entries(0):
        if kind not in (RT_VERSION, RT_MANIFEST):
            continue
        if not type_entry & 0x80000000:
            raise PeResourceError("metadata resource type is not a directory")
        names = 0
        for _name, name_entry in entries(type_entry & 0x7FFFFFFF):
            names += 1
            if not name_entry & 0x80000000:
                raise PeResourceError("metadata resource has no language directory")
            languages = 0
            for _language, data_entry in entries(name_entry & 0x7FFFFFFF):
                languages += 1
                if data_entry & 0x80000000 or data_entry > resource_size - 16:
                    raise PeResourceError("invalid metadata resource data entry")
                rva = read_u32(payload, base + data_entry)
                size = read_u32(payload, base + data_entry + 4)
                if size == 0:
                    raise PeResourceError("empty metadata resource")
                data = checked_slice(payload, rva_to_file_offset(sections, rva, size), size)
                if retired_identity_strings(Path("Sniptale.exe"), data):
                    label = "VERSIONINFO" if kind == RT_VERSION else "manifest"
                    raise PeResourceError(f"{label} metadata contains a retired product root")
                if kind == RT_VERSION:
                    verify_version(data, version)
                    seen_version = True
            if not languages:
                raise PeResourceError("metadata resource has no languages")
        if not names:
            raise PeResourceError("metadata resource has no names")
    if not seen_version:
        raise PeResourceError("missing VERSIONINFO")


def verify(path: Path, version: str) -> None:
    payload = path.read_bytes()
    if retired_identity_strings(path, b""):
        raise PeResourceError("built executable filename contains a retired product root")
    if checked_slice(payload, 0, 2) != b"MZ":
        raise PeResourceError("missing DOS signature")
    pe_offset = read_u32(payload, 0x3C)
    if checked_slice(payload, pe_offset, 4) != b"PE\0\0":
        raise PeResourceError("missing PE signature")
    coff_offset = pe_offset + 4
    section_count = read_u16(payload, coff_offset + 2)
    optional_size = read_u16(payload, coff_offset + 16)
    optional_offset = coff_offset + 20
    if read_u16(payload, optional_offset) != 0x20B:
        raise PeResourceError("expected a PE32+ executable")
    if read_u16(payload, optional_offset + 68) != WINDOWS_GUI_SUBSYSTEM:
        raise PeResourceError("expected Windows GUI subsystem")
    if optional_size < 136:
        raise PeResourceError("truncated PE32+ optional header")
    resource_rva = read_u32(payload, optional_offset + 112 + (2 * 8))
    resource_size = read_u32(payload, optional_offset + 112 + (2 * 8) + 4)
    if resource_rva == 0 or resource_size == 0:
        raise PeResourceError("missing resource directory")
    section_offset = optional_offset + optional_size
    sections: list[tuple[int, int, int, int]] = []
    for index in range(section_count):
        offset = section_offset + (index * 40)
        checked_slice(payload, offset, 40)
        sections.append(
            (
                read_u32(payload, offset + 12),
                read_u32(payload, offset + 8),
                read_u32(payload, offset + 20),
                read_u32(payload, offset + 16),
            )
        )
    resource_base = rva_to_file_offset(sections, resource_rva, resource_size)
    checked_slice(payload, resource_base, resource_size)
    verify_identity_resources(payload, sections, resource_base, resource_size, version)
    for icon_id in (101, 102, 103):
        resource_data_size(payload, resource_base, RT_GROUP_ICON, icon_id)
    resource_data_size(payload, resource_base, RT_MANIFEST, 1)


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: verify_windows_pe_resources.py <sniptale-native-agent.exe>", file=sys.stderr)
        return 2
    path = Path(sys.argv[1])
    try:
        cargo = Path(__file__).resolve().parents[3] / "Cargo.toml"
        verify(path, tomllib.loads(cargo.read_text(encoding="utf-8"))["package"]["version"])
    except (OSError, PeResourceError, struct.error) as error:
        print(f"FAIL Windows PE resource verification: {path}: {error}", file=sys.stderr)
        return 1
    print(f"OK Windows PE resource verification: {path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
