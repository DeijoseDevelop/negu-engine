#!/usr/bin/env python3
"""Descarga y verifica la integridad SHA-256 de las bibliotecas fijadas en manifest.json."""
import hashlib
import json
import sys
import tarfile
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
MANIFEST = HERE / "manifest.json"
VENDOR = HERE / "vendor"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    update_hashes = "--update-hashes" in sys.argv
    fast_only = "--fast" in sys.argv
    data = json.loads(MANIFEST.read_text(encoding="utf-8"))
    VENDOR.mkdir(parents=True, exist_ok=True)
    changed = False
    for lib in data["libraries"]:
        if lib.get("skip_reason"):
            continue
        if fast_only and not lib.get("fast"):
            continue
        name = lib["name"]
        version = lib["version"]
        dest_dir = VENDOR / f"{name}-{version}"
        tgz = VENDOR / f"{name}-{version}.tgz"
        if not tgz.exists():
            print(f"Downloading {name}@{version} ...")
            urllib.request.urlretrieve(lib["tarball_url"], tgz)
        digest = sha256_file(tgz)
        expected = lib.get("tarball_sha256", "")
        if not expected:
            if update_hashes:
                lib["tarball_sha256"] = digest
                changed = True
                print(f"  pinned sha256={digest}")
            else:
                print(f"ERROR: {name}@{version} missing tarball_sha256 (got {digest})", file=sys.stderr)
                return 1
        elif digest != expected:
            print(f"ERROR: {name}@{version} sha256 mismatch: {digest} != {expected}", file=sys.stderr)
            return 1
        entry_path = dest_dir / lib["entry"]
        if not entry_path.exists():
            dest_dir.mkdir(parents=True, exist_ok=True)
            with tarfile.open(tgz, "r:gz") as tf:
                tf.extractall(dest_dir, filter="data")
        if not entry_path.exists():
            print(f"ERROR: entry not found for {name}@{version}: {entry_path}", file=sys.stderr)
            return 1
        print(f"OK {name}@{version} -> {lib['entry']} ({entry_path.stat().st_size} B)")
    if changed:
        MANIFEST.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
