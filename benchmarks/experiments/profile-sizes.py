"""Mide artefactos aislados, costes marginales de `minimal_host` por feature y `opt-level` 2/3/s/z (B4)."""
import hashlib
import json
import os
import platform
import shutil
import subprocess
import tempfile
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TARGET = ROOT / "target" / "profile-sizes"
EXE = ".exe" if os.name == "nt" else ""


def output(*args, env=None):
    return subprocess.check_output(args, cwd=ROOT, text=True, env=env).strip()


def artifact(path):
    data = path.read_bytes()
    return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}


def build_variant(name, recipe, bin_rel, profile="release-size", extra_env=None):
    target = TARGET / name
    env = os.environ.copy()
    if extra_env:
        env.update(extra_env)
    args = [
        "cargo", "build", "--locked", "--profile", profile,
        "--target-dir", str(target), *recipe,
    ]
    subprocess.run(args, cwd=ROOT, check=True, env=env)
    path = target / profile / (bin_rel + EXE)
    return path, {**artifact(path), "command": args, "profile": profile, "env": extra_env or {}}


def main():
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    result = {
        "utc": stamp,
        "commit": output("git", "rev-parse", "HEAD"),
        "dirty": bool(output("git", "status", "--porcelain")),
        "rustc": output("rustc", "-vV"),
        "host": platform.platform(),
        "rustflags": os.getenv("RUSTFLAGS", ""),
        "panic_policy": "unwind (por defecto en workspace)",
        "artifacts": {},
        "minimal_host_features": {},
        "minimal_host_opt_levels": {},
        "ffi_release_size": {},
        "workloads": {},
    }

    cli_recipes = {
        "core": ["-p", "negu-cli"],
        "full": ["-p", "negu-cli", "--features", "full"],
        "nano": ["-p", "negu-engine", "--no-default-features", "--features", "nano", "--example", "nano"],
    }
    bins = {}
    for name, recipe in cli_recipes.items():
        bin_rel = "examples/nano" if name == "nano" else "negu"
        path, meta = build_variant(name, recipe, bin_rel)
        bins[name] = path
        result["artifacts"][name] = meta

    # FFI static/dynamic libraries under release-size
    ffi_target = TARGET / "ffi"
    subprocess.run(
        ["cargo", "build", "--locked", "--profile", "release-size", "--target-dir", str(ffi_target), "-p", "negu-ffi"],
        cwd=ROOT, check=True,
    )
    for lib_name in ["libnegu.so", "libnegu.a"]:
        p = ffi_target / "release-size" / lib_name
        if p.exists():
            result["ffi_release_size"][lib_name] = artifact(p)

    # Identical minimal_host across feature combinations (release-size)
    mh_recipes = {
        "runtime-only": ["-p", "negu-engine", "--no-default-features", "--example", "minimal_host"],
        "nano": ["-p", "negu-engine", "--no-default-features", "--features", "nano", "--example", "minimal_host"],
        "nano-fixed-handles": ["-p", "negu-engine", "--no-default-features", "--features", "fixed-handles", "--example", "minimal_host"],
        "core": ["-p", "negu-engine", "--example", "minimal_host"],
        "core-intl": ["-p", "negu-engine", "--features", "intl", "--example", "minimal_host"],
        "full": ["-p", "negu-engine", "--features", "full", "--example", "minimal_host"],
        "full-intl": ["-p", "negu-engine", "--features", "full,intl", "--example", "minimal_host"],
        "core-aot-hooks": ["-p", "negu-engine", "--features", "aot-hooks", "--example", "minimal_host"],
    }
    for name, recipe in mh_recipes.items():
        _, meta = build_variant(f"mh-{name}", recipe, "examples/minimal_host")
        result["minimal_host_features"][name] = meta
        print(f"mh/{name}: {meta['bytes']} B", flush=True)

    # opt-level 2, 3, s, z comparison on minimal_host (nano & core), LTO fat, codegen-units=1, stripped, panic=unwind/abort recorded
    opt_skip = os.getenv("NEGU_SKIP_OPT", "") == "1"
    if not opt_skip:
        for variant_name, recipe in [
            ("nano", ["-p", "negu-engine", "--no-default-features", "--features", "nano", "--example", "minimal_host"]),
            ("core", ["-p", "negu-engine", "--example", "minimal_host"]),
        ]:
            rows = {}
            for opt in ["2", "3", "s", "z"]:
                for panic in ["unwind", "abort"]:
                    env = {
                        "CARGO_PROFILE_RELEASE_OPT_LEVEL": opt,
                        "CARGO_PROFILE_RELEASE_LTO": "fat",
                        "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "1",
                        "CARGO_PROFILE_RELEASE_STRIP": "symbols",
                        "CARGO_PROFILE_RELEASE_PANIC": panic,
                    }
                    tag = f"opt-{variant_name}-{opt}-{panic}"
                    _, meta = build_variant(tag, recipe, "examples/minimal_host", profile="release", extra_env=env)
                    rows[f"{opt}_{panic}"] = {"bytes": meta["bytes"], "sha256": meta["sha256"], "panic": panic, "opt_level": opt}
                    print(f"opt/{variant_name}/{opt}/{panic}: {meta['bytes']} B", flush=True)
                    shutil.rmtree(TARGET / tag, ignore_errors=True)
            result["minimal_host_opt_levels"][variant_name] = rows

    # Validate .nbc parity with and without DEBUG; Nano must reject modern-only workloads cleanly.
    with tempfile.TemporaryDirectory() as tmp:
        for source in sorted((ROOT / "benchmarks/workloads").glob("*.js")):
            row = {"source": artifact(source)}
            for label, flags in [("debug", []), ("compact", ["--strip-debug"])]:
                image = Path(tmp) / (source.stem + ".nbc")
                output(bins["core"], "build", source, "--target", "bytecode", *flags, "-o", image)
                row[label] = artifact(image)
                for name, binary in bins.items():
                    args = [binary, image] if name == "nano" else [binary, "run", image, "--tier", "t0"]
                    p = subprocess.run(args, cwd=ROOT, capture_output=True, text=True)
                    if name == "nano" and p.returncode != 0:
                        if "RequiresModernRuntime" in p.stderr:
                            row[f"nano_{label}_status"] = "rejected:RequiresModernRuntime"
                            continue
                        if source.name == "promises-burst.js" and "Promise is not defined" in p.stderr:
                            row[f"nano_{label}_status"] = "rejected:ReferenceError(Promise)"
                            continue
                        raise RuntimeError(f"Error inesperado en nano/{source.name}/{label}: {p.stderr}")
                    if p.returncode != 0:
                        raise RuntimeError(f"Error en {name}/{source.name}/{label}: {p.stderr}")
                    value = p.stdout.strip()
                    if row.setdefault("stdout", value) != value:
                        raise RuntimeError(f"Salida divergente en {name}, {source.name}, {label}: {value!r} != {row['stdout']!r}")
                    if name == "nano":
                        row[f"nano_{label}_status"] = "ok"
            result["workloads"][source.name] = row

    dest = ROOT / "benchmarks/results" / "b4-profile-costs"
    dest.mkdir(parents=True, exist_ok=True)
    (dest / "sizes.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(dest / "sizes.json")


if __name__ == "__main__":
    main()
