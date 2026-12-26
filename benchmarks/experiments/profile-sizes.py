"""Mide artefactos aislados y comprueba paridad de .nbc con y sin DEBUG."""
import hashlib
import json
import os
import platform
import subprocess
import tempfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGET = ROOT / "target" / "profile-sizes"
EXE = ".exe" if os.name == "nt" else ""


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def artifact(path):
    data = path.read_bytes()
    return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}


def main():
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    result = {
        "utc": stamp,
        "commit": output("git", "rev-parse", "HEAD"),
        "dirty": bool(output("git", "status", "--porcelain")),
        "rustc": output("rustc", "-vV"),
        "host": platform.platform(),
        "rustflags": os.getenv("RUSTFLAGS", ""),
        "artifacts": {},
        "workloads": {},
    }
    recipes = {
        "core": ["-p", "negu-cli"],
        "full": ["-p", "negu-cli", "--features", "full"],
        "nano": ["-p", "negu-engine", "--no-default-features", "--features", "nano", "--example", "nano"],
    }
    bins = {}
    for name, recipe in recipes.items():
        target = TARGET / name
        args = ["cargo", "build", "--locked", "--profile", "release-size", "--target-dir", str(target), *recipe]
        subprocess.run(args, cwd=ROOT, check=True)
        binary = "examples/nano" if name == "nano" else "negu"
        bins[name] = target / "release-size" / (binary + EXE)
        result["artifacts"][name] = {**artifact(bins[name]), "command": args}

    with tempfile.TemporaryDirectory() as tmp:
        for source in sorted((ROOT / "benchmarks/workloads").glob("*.js")):
            row = {"source": artifact(source)}
            for label, flags in [("debug", []), ("compact", ["--strip-debug"])]:
                image = Path(tmp) / (source.stem + ".nbc")
                output(bins["core"], "build", source, "--target", "bytecode", *flags, "-o", image)
                row[label] = artifact(image)
                for name, binary in bins.items():
                    args = [image] if name == "nano" else ["run", image, "--tier", "t0"]
                    value = output(binary, *args)
                    if row.setdefault("stdout", value) != value:
                        raise RuntimeError(f"Salida divergente en {name}, {source.name}, {label}")
            result["workloads"][source.name] = row
    dest = ROOT / "benchmarks/results" / ("sizes-" + stamp)
    dest.mkdir(parents=True)
    (dest / "sizes.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(dest)


if __name__ == "__main__":
    main()
