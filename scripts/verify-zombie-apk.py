#!/usr/bin/env python3
"""Verify the built APK's independent identity, actual native ABI and revision."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import zipfile

PACKAGE = "tw.lijiabao.defendtaipei.zombie"
LIBRARY = "libdefend_taipei_zombie_android.so"
MACHINES = {"arm64-v8a": 183, "x86_64": 62}


def find_aapt() -> str:
    if found := shutil.which("aapt"):
        return found
    for variable in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        if location := os.environ.get(variable):
            candidates = sorted((Path(location) / "build-tools").glob("*/aapt"))
            if candidates:
                return str(candidates[-1])
    raise RuntimeError("aapt is required to inspect the compiled Android manifest")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("apk", type=Path)
    parser.add_argument("--abi", required=True, choices=MACHINES)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}", args.revision):
        raise ValueError("Expected the exact compiled Git commit SHA")
    badging = subprocess.check_output(
        [find_aapt(), "dump", "badging", str(args.apk)], text=True
    )
    package = re.search(r"^package: name='([^']+)'", badging, re.M)
    activity = re.search(r"^launchable-activity: name='([^']+)'", badging, re.M)
    if not package or package[1] != PACKAGE:
        raise AssertionError(f"Wrong installed application ID: {package}")
    if not activity or activity[1] != PACKAGE + ".MainActivity":
        raise AssertionError(f"Wrong Android entry point: {activity}")
    with zipfile.ZipFile(args.apk) as archive:
        if broken := archive.testzip():
            raise AssertionError(f"Corrupt APK member: {broken}")
        libraries = [name for name in archive.namelist() if name.startswith("lib/") and name.endswith(".so")]
        abis = sorted({name.split("/")[1] for name in libraries})
        if abis != [args.abi]:
            raise AssertionError(f"Unexpected packaged ABIs: {abis}")
        if any(name.endswith("/libdefend_taipei_android.so") for name in libraries):
            raise AssertionError("The original application's Rust library was packaged")
        native_path = f"lib/{args.abi}/{LIBRARY}"
        native = archive.read(native_path)
        if native[:6] != b"\x7fELF\x02\x01":
            raise AssertionError("Expected a 64-bit little-endian ELF library")
        machine = struct.unpack_from("<H", native, 18)[0]
        if machine != MACHINES[args.abi]:
            raise AssertionError(f"ELF machine {machine} does not match {args.abi}")
        if args.revision.encode("ascii") not in native:
            raise AssertionError("Native library does not contain the tested source revision")
        # Check delivered assets, including the rebuilt UI font, against this checkout.
        asset_root = Path(__file__).resolve().parents[1] / "assets"
        verified = 0
        for source in sorted(asset_root.rglob("*")):
            if source.is_file() and not any(part.startswith(".") for part in source.relative_to(asset_root).parts):
                packaged = "assets/" + source.relative_to(asset_root).as_posix()
                if archive.read(packaged) != source.read_bytes():
                    raise AssertionError(f"Packaged asset differs from source: {packaged}")
                verified += 1
    report = {
        "success": True,
        "package": package[1],
        "activity": activity[1],
        "abi": args.abi,
        "native_library": native_path,
        "source_revision": args.revision,
        "verified_assets": verified,
        "bytes": args.apk.stat().st_size,
        "sha256": hashlib.sha256(args.apk.read_bytes()).hexdigest(),
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
