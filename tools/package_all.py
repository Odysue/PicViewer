#!/usr/bin/env python3
"""One-command multi-platform packaging.

Two modes:

  local   - Package for the current platform only (delegates to package.py).
            Usage: python tools/package_all.py local

  sync    - Synchronize artifacts produced on each platform into one directory.
            Intended to run in CI after the matrix builds finish. It copies
            dist/<platform>-<arch>/* into dist/all/ and writes a manifest with
            SHA-256 checksums, so a single folder can be uploaded/distributed.
            Usage: python tools/package_all.py sync

  verify  - Verify the checksums in dist/all/manifest.json.
            Usage: python tools/package_all.py verify

Real cross-compilation of GPUI apps requires each platform's native toolchain,
so CI uses a matrix of Windows/macOS/Linux runners (see .github/workflows),
each running `package.py`. This script is the local entry point and the
artifact aggregator.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DIST = os.path.join(ROOT, "dist")
ALL = os.path.join(DIST, "all")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def cmd_local():
    script = os.path.join(ROOT, "tools", "package.py")
    subprocess.run([sys.executable, script], check=True, cwd=ROOT)


def cmd_sync():
    os.makedirs(ALL, exist_ok=True)
    cargo_toml = os.path.join(ROOT, "Cargo.toml")
    with open(cargo_toml, encoding="utf-8") as handle:
        match = re.search(r'^version\s*=\s*"([^"]+)"', handle.read(), re.MULTILINE)
    manifest = {"version": match.group(1) if match else "0.0.0", "artifacts": []}
    for entry in sorted(os.listdir(DIST)):
        platform_dir = os.path.join(DIST, entry)
        if entry == "all" or not os.path.isdir(platform_dir):
            continue
        for name in sorted(os.listdir(platform_dir)):
            source = os.path.join(platform_dir, name)
            if not os.path.isfile(source):
                continue
            target = os.path.join(ALL, name)
            shutil.copy2(source, target)
            manifest["artifacts"].append({
                "platform": entry,
                "file": name,
                "sha256": sha256(target),
                "bytes": os.path.getsize(target),
            })
            print(f"Synced {entry}/{name}")
    manifest_path = os.path.join(ALL, "manifest.json")
    with open(manifest_path, "w", encoding="utf-8") as handle:
        json.dump(manifest, handle, indent=2, ensure_ascii=False)
    print(f"Manifest written to {manifest_path} ({len(manifest['artifacts'])} artifacts)")


def cmd_verify():
    manifest_path = os.path.join(ALL, "manifest.json")
    with open(manifest_path, encoding="utf-8") as handle:
        manifest = json.load(handle)
    ok = True
    for artifact in manifest["artifacts"]:
        path = os.path.join(ALL, artifact["file"])
        if not os.path.isfile(path):
            print(f"MISSING {artifact['file']}")
            ok = False
        elif sha256(path) != artifact["sha256"]:
            print(f"CHECKSUM MISMATCH {artifact['file']}")
            ok = False
        else:
            print(f"OK {artifact['file']}")
    if not ok:
        sys.exit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("local", "sync", "verify"))
    args = parser.parse_args()
    {"local": cmd_local, "sync": cmd_sync, "verify": cmd_verify}[args.mode]()


if __name__ == "__main__":
    main()
