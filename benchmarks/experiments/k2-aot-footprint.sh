#!/usr/bin/env bash
# Medición reproducible de huella AOT (K2): distingue compilador (con/sin Cranelift),
# staticlib libnegu_aot_rt.a, objeto .o, ejecutable enlazado (con/sin --gc-sections y strip)
# y memoria RSS de ejecución. Debe invocarse bajo `scripts/limit-load.sh`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT_DIR="$ROOT/benchmarks/results/k-aot-abi"
OUT_JSON="$OUT_DIR/k2_footprint.json"
WORK_DIR="$(mktemp -d /tmp/negu_k2_XXXXXX)"
trap 'rm -rf "$WORK_DIR"' EXIT
mkdir -p "$OUT_DIR"

echo "[k2] compilando rss-run..."
cc -O2 -Wall -Wextra -Werror "$ROOT/benchmarks/loaders/rss-run.c" -o "$WORK_DIR/rss-run"

AOT_MANIFEST="$ROOT/backends/negu-aot/Cargo.toml"
LLVM_TARGET="$WORK_DIR/llvm_only_target"

echo "[k2] compilando negu-cli (release) para referencia .nbc..."
cargo build --release --manifest-path "$ROOT/Cargo.toml" -p negu-cli >/dev/null
NEGU_BIN="$ROOT/target/release/negu"

# Compilaciones secuenciales separando variantes y perfiles.
for prof in release release-size release-fast; do
  if [ "$prof" = "release" ]; then
    pflag=(--release)
  else
    pflag=(--profile "$prof")
  fi
  echo "[k2] negu-aot + negu-aot-rt (con cranelift, $prof)..."
  cargo build "${pflag[@]}" --manifest-path "$AOT_MANIFEST" -p negu-aot -p negu-aot-rt >/dev/null
  echo "[k2] negu-aot (llvm-only, $prof)..."
  cargo build "${pflag[@]}" --manifest-path "$AOT_MANIFEST" -p negu-aot --no-default-features --target-dir "$LLVM_TARGET" >/dev/null
done

python3 - "$ROOT" "$WORK_DIR" "$LLVM_TARGET" "$NEGU_BIN" "$OUT_JSON" <<'PY'
import json, os, shutil, statistics, subprocess, sys, time

root, work_dir, llvm_target, negu_bin, out_json = sys.argv[1:]
rss_run = os.path.join(work_dir, "rss-run")
aot_target = os.path.join(root, "backends", "negu-aot", "target")

def cmd_out(cmd):
    return subprocess.check_output(cmd, text=True).strip()

def count_lock_deps(lock_path):
    with open(lock_path) as f:
        return sum(1 for line in f if line.startswith("source = "))

def file_size(path):
    return os.path.getsize(path)

def stats(samples):
    s = sorted(samples)
    return {
        "median": statistics.median(s),
        "stdev": statistics.stdev(s) if len(s) > 1 else 0.0,
        "p95": s[round((len(s) - 1) * 0.95)],
        "p99": s[round((len(s) - 1) * 0.99)],
        "min": s[0],
        "max": s[-1],
        "raw": samples,
    }

def measure_run(bin_path, n_runs=10, warmup=1):
    stat_file = os.path.join(work_dir, "stat.txt")
    last_out = None
    for _ in range(warmup):
        p = subprocess.run([rss_run, stat_file, bin_path], capture_output=True, text=True, check=True)
        last_out = p.stdout
    times_ms = []
    rss_kib = []
    for _ in range(n_runs):
        p = subprocess.run([rss_run, stat_file, bin_path], capture_output=True, text=True, check=True)
        kv = dict(line.split("=", 1) for line in open(stat_file).read().strip().splitlines())
        assert int(kv["exit_code"]) == 0, f"fallo {bin_path}: {p.stderr}"
        times_ms.append(int(kv["wall_ns"]) / 1e6)
        rss_kib.append(int(kv["maxrss_kib"]))
        last_out = p.stdout
    return {
        "time_ms": stats(times_ms),
        "rss_kib": stats(rss_kib),
        "stdout_bytes": len(last_out.encode("utf-8")),
    }

meta = {
    "head_commit": cmd_out(["git", "-C", root, "rev-parse", "HEAD"]),
    "rustc": cmd_out(["rustc", "--version"]),
    "clang": cmd_out(["clang", "--version"]).splitlines()[0],
    "gcc": cmd_out(["gcc", "--version"]).splitlines()[0],
    "kernel": cmd_out(["uname", "-srm"]),
    "cpu": next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "unknown"),
    "limits": "scripts/limit-load.sh (CPUQuota=75%, nice 15, MemoryHigh=2G, MemoryMax=3G, Swap=0, 1 worker)",
    "root_cargo_lock_external_deps": count_lock_deps(os.path.join(root, "Cargo.lock")),
    "aot_cargo_lock_external_deps": count_lock_deps(os.path.join(root, "backends", "negu-aot", "Cargo.lock")),
}

artifacts = {
    "negu_cli_release_bytes": file_size(negu_bin),
    "compiler_and_rt": {},
}
for prof in ("release", "release-size", "release-fast"):
    artifacts["compiler_and_rt"][prof] = {
        "negu_aot_with_cranelift_bytes": file_size(os.path.join(aot_target, prof, "negu-aot")),
        "negu_aot_llvm_only_bytes": file_size(os.path.join(llvm_target, prof, "negu-aot")),
        "libnegu_aot_rt_a_bytes": file_size(os.path.join(aot_target, prof, "libnegu_aot_rt.a")),
    }

aot_bin = os.path.join(aot_target, "release", "negu-aot")
workloads = ["fibonacci", "app-bundle"]
programs = {}

for name in workloads:
    js_path = os.path.join(root, "benchmarks", "workloads", f"{name}.js")
    nbc_path = os.path.join(work_dir, f"{name}.nbc")
    subprocess.run([negu_bin, "build", js_path, "--target", "bytecode", "--strip-debug", "-o", nbc_path], check=True)
    ref_out = subprocess.check_output([negu_bin, "run", nbc_path, "--tier", "t0"], text=True)
    rows = {}
    for rt_prof in ("release", "release-size"):
        rt_lib = os.path.join(aot_target, rt_prof, "libnegu_aot_rt.a")
        for backend, opt in [("llvm", "2"), ("llvm", "z"), ("cranelift", "2"), ("cranelift", "z")]:
            for gc_sec in (False, True):
                tag = f"{backend}_O{opt}_rt-{rt_prof}_gcsec-{int(gc_sec)}"
                out_bin = os.path.join(work_dir, f"{name}_{tag}")
                out_obj = os.path.join(work_dir, f"{name}_{tag}.o")
                rep_json = os.path.join(work_dir, f"{name}_{tag}.report.json")
                cmd = [
                    aot_bin, "build", nbc_path,
                    "--backend", backend, "--opt", opt,
                    "--emit-obj", out_obj,
                    "--rt-lib", rt_lib,
                    "--report-json", rep_json,
                    "-o", out_bin,
                ]
                if gc_sec:
                    cmd.append("--gc-sections")
                print(f"[k2] {name}: {tag}", flush=True)
                t0 = time.perf_counter_ns()
                subprocess.run(cmd, capture_output=True, text=True, check=True)
                compile_ms = (time.perf_counter_ns() - t0) / 1e6
                actual_out = subprocess.check_output([out_bin], text=True)
                assert actual_out == ref_out, f"divergencia en {name} {tag}: {actual_out!r} vs {ref_out!r}"
                stripped = out_bin + ".stripped"
                shutil.copy2(out_bin, stripped)
                subprocess.run(["strip", "--strip-all", stripped], check=True)
                rep = json.load(open(rep_json))
                run_stats = measure_run(out_bin, n_runs=10, warmup=1)
                rows[tag] = {
                    "backend": backend,
                    "opt": opt,
                    "rt_profile": rt_prof,
                    "gc_sections": gc_sec,
                    "compile_ms": round(compile_ms, 2),
                    "obj_bytes": file_size(out_obj),
                    "bin_bytes": file_size(out_bin),
                    "bin_stripped_bytes": file_size(stripped),
                    "native_fns": rep["native_fns"],
                    "total_fns": rep["total_fns"],
                    "fallback_fns": rep["fallback_fns"],
                    "time_ms": run_stats["time_ms"],
                    "rss_kib": run_stats["rss_kib"],
                }
    programs[name] = {
        "nbc_bytes": file_size(nbc_path),
        "variants": rows,
    }

result = {
    "meta": meta,
    "artifacts": artifacts,
    "programs": programs,
}
with open(out_json, "w") as f:
    json.dump(result, f, indent=2)

print(f"\n=== K2 GUARDADO EN {out_json} ===")
print(f"Deps Cargo.lock: raiz={meta['root_cargo_lock_external_deps']} aot={meta['aot_cargo_lock_external_deps']}")
for prof, d in artifacts["compiler_and_rt"].items():
    print(f"  {prof:12s} | negu-aot(+CL)={d['negu_aot_with_cranelift_bytes']:>9d} B | llvm-only={d['negu_aot_llvm_only_bytes']:>9d} B | libnegu_aot_rt.a={d['libnegu_aot_rt_a_bytes']:>10d} B")
for name, p in programs.items():
    print(f"\nPrograma {name} (.nbc={p['nbc_bytes']} B):")
    for tag, r in p["variants"].items():
        print(f"  {tag:36s} | o={r['obj_bytes']:>6d} B | bin={r['bin_bytes']:>8d} B | strip={r['bin_stripped_bytes']:>8d} B | t={r['time_ms']['median']:>6.2f} ms | rss={r['rss_kib']['median']/1024:.2f} MiB | fn={r['native_fns']}/{r['total_fns']}")
PY
