#!/usr/bin/env python3
"""Fail when an Android shared library is not 16 KB page-size compatible.

Android 15+ devices may run with 16 KB memory pages. The dynamic linker then
refuses to map a library whose PT_LOAD segments are still aligned to 4 KB, so
the launch fails outright instead of merely running slower. Both build paths
(the cargo/NDK output and the payload inside the APK) are checked here.

Usage:
  verify-so-16kb.py <library.so> [...]
  verify-so-16kb.py --apk <app.apk> --abi arm64-v8a

Exit status is 1 for any library that is missing a 16 KB-aligned LOAD segment.
`llvm-readelf -lW` from the Android NDK is used when available; otherwise the
ELF program headers are parsed directly (the APK case needs a temporary
extraction either way).
"""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import zipfile

PAGE_SIZE_16K = 0x4000
PT_LOAD = 1


def find_llvm_readelf() -> str | None:
    if found := shutil.which("llvm-readelf"):
        return found
    for variable in ("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "ANDROID_NDK_LATEST_HOME"):
        root = os.environ.get(variable)
        if not root:
            continue
        prebuilts = Path(root) / "toolchains" / "llvm" / "prebuilt"
        for candidate in sorted(prebuilts.glob("*/bin/llvm-readelf*")):
            if candidate.is_file():
                return str(candidate)
    return None


def load_alignments_with_readelf(readelf: str, library: Path) -> list[int]:
    completed = subprocess.run(
        [readelf, "-lW", str(library)],
        check=True,
        capture_output=True,
        text=True,
    )
    aligns: list[int] = []
    for line in completed.stdout.splitlines():
        fields = line.split()
        if len(fields) >= 8 and fields[0] == "LOAD":
            try:
                aligns.append(int(fields[-1], 16))
            except ValueError:
                raise SystemExit(f"Unexpected LOAD alignment field in llvm-readelf output: {line!r}")
    return aligns


def load_alignments_from_elf(library: Path) -> list[int]:
    data = library.read_bytes()
    if len(data) < 64 or data[:4] != b"\x7fELF":
        raise ValueError("not an ELF file")
    elf_class = data[4]
    little_endian = data[5] == 1
    order = "<" if little_endian else ">"
    if elf_class == 2:  # ELF64
        phoff = struct.unpack_from(order + "Q", data, 0x20)[0]
        phentsize = struct.unpack_from(order + "H", data, 0x36)[0]
        phnum = struct.unpack_from(order + "H", data, 0x38)[0]
        align_offset = 48
        align_format = "Q"
    elif elf_class == 1:  # ELF32
        phoff = struct.unpack_from(order + "I", data, 0x1C)[0]
        phentsize = struct.unpack_from(order + "H", data, 0x2A)[0]
        phnum = struct.unpack_from(order + "H", data, 0x2C)[0]
        align_offset = 28
        align_format = "I"
    else:
        raise ValueError(f"unknown ELF class {elf_class}")
    aligns: list[int] = []
    for index in range(phnum):
        base = phoff + index * phentsize
        if base + phentsize > len(data):
            raise ValueError("truncated program header table")
        p_type = struct.unpack_from(order + "I", data, base)[0]
        if p_type != PT_LOAD:
            continue
        aligns.append(struct.unpack_from(order + align_format, data, base + align_offset)[0])
    return aligns


def check(library: Path, readelf: str | None) -> tuple[str, bool, str]:
    if readelf:
        aligns = load_alignments_with_readelf(readelf, library)
        source = "llvm-readelf -lW"
    else:
        aligns = load_alignments_from_elf(library)
        source = "ELF program headers"
    if not aligns:
        return str(library), False, f"{source}: no PT_LOAD segment found"
    bad = [value for value in aligns if value != PAGE_SIZE_16K]
    detail = ", ".join(f"0x{value:x}" for value in aligns)
    if bad:
        return str(library), False, f"{source}: PT_LOAD alignment {detail} (need 0x4000)"
    return str(library), True, f"{source}: PT_LOAD alignment {detail}"


def library_names_in_apk(apk: Path, abi: str) -> list[str]:
    prefix = f"lib/{abi}/"
    with zipfile.ZipFile(apk) as package:
        return sorted(
            name
            for name in package.namelist()
            if name.startswith(prefix) and name.endswith(".so")
        )


def extract_from_apk(apk: Path, entries: list[str], directory: Path) -> list[Path]:
    extracted: list[Path] = []
    with zipfile.ZipFile(apk) as package:
        for entry in entries:
            target = directory / Path(entry).name
            target.write_bytes(package.read(entry))
            extracted.append(target)
    return extracted


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("libraries", nargs="*", type=Path, help="shared libraries to check")
    parser.add_argument("--apk", type=Path, help="check every .so packaged for --abi")
    parser.add_argument("--abi", default="arm64-v8a", help="ABI directory inside --apk")
    args = parser.parse_args()

    if not args.apk and not args.libraries:
        parser.error("give at least one library, or --apk")

    readelf = find_llvm_readelf()
    print(f"16 KB page-size gate ({'llvm-readelf' if readelf else 'built-in ELF parser'})")

    failures = 0
    checked = 0

    def report(path: Path) -> None:
        nonlocal failures, checked
        name, ok, detail = check(path, readelf)
        checked += 1
        print(f"  {'PASS' if ok else 'FAIL'} {name}: {detail}")
        if not ok:
            failures += 1

    if args.apk:
        entries = library_names_in_apk(args.apk, args.abi)
        if not entries:
            print(f"FAIL {args.apk}: no lib/{args.abi}/*.so entries", file=sys.stderr)
            return 1
        print(f"  {args.apk}: {len(entries)} packaged librar{'y' if len(entries) == 1 else 'ies'} for {args.abi}")
        with tempfile.TemporaryDirectory(prefix="so-16kb-") as directory:
            for library in extract_from_apk(args.apk, entries, Path(directory)):
                report(library)

    for library in args.libraries:
        if not library.is_file():
            print(f"FAIL {library}: file does not exist", file=sys.stderr)
            failures += 1
            continue
        report(library)

    if failures:
        print(f"FAILED: {failures} of {checked} shared libraries are not 16 KB aligned", file=sys.stderr)
        return 1
    print(f"OK: {checked} shared librar{'y' if checked == 1 else 'ies'} 16 KB aligned")
    return 0


if __name__ == "__main__":
    sys.exit(main())
