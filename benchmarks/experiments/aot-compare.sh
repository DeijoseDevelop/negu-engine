#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT_DIR="$ROOT/benchmarks/results/fase6_aot"
WORK_DIR="$(mktemp -d /tmp/negu_aot_bench_XXXXXX)"
trap 'rm -rf "$WORK_DIR"' EXIT
mkdir -p "$OUT_DIR"

echo "[aot-bench] compilando rss-run..."
cc -O2 -Wall -Wextra -Werror "$ROOT/benchmarks/loaders/rss-run.c" -o "$WORK_DIR/rss-run"

echo "[aot-bench] compilando negu (release) y negu-aot (release / release-size / llvm-only)..."
cargo build --release --manifest-path "$ROOT/Cargo.toml" -p negu-cli >/dev/null
cargo build --release --manifest-path "$ROOT/backends/negu-aot/Cargo.toml" >/dev/null
NEGU_BIN="$ROOT/target/release/negu"
AOT_BIN="$ROOT/backends/negu-aot/target/release/negu-aot"
RT_LIB="$ROOT/backends/negu-aot/target/release/libnegu_aot_rt.a"

# Tamaños del compilador y bibliotecas (sin alterar target/release por defecto).
AOT_SIZE_CL_REL="$(stat -c%s "$AOT_BIN")"
RT_LIB_SIZE="$(stat -c%s "$RT_LIB")"
NEGU_CLI_SIZE="$(stat -c%s "$NEGU_BIN")"
cargo build --profile release-size --manifest-path "$ROOT/backends/negu-aot/Cargo.toml" -p negu-aot >/dev/null
AOT_SIZE_CL_Z="$(stat -c%s "$ROOT/backends/negu-aot/target/release-size/negu-aot")"
cargo build --release --manifest-path "$ROOT/backends/negu-aot/Cargo.toml" -p negu-aot --no-default-features --target-dir "$WORK_DIR/llvm_only_target" >/dev/null
AOT_SIZE_LLVM_ONLY="$(stat -c%s "$WORK_DIR/llvm_only_target/release/negu-aot")"
ROOT_DEPS="$(grep -c 'source =' "$ROOT/Cargo.lock" || true)"
AOT_DEPS="$(grep -c 'source =' "$ROOT/backends/negu-aot/Cargo.lock" || true)"

python3 - "$ROOT" "$OUT_DIR" "$WORK_DIR" "$NEGU_BIN" "$AOT_BIN" "$RT_LIB" \
    "$NEGU_CLI_SIZE" "$AOT_SIZE_CL_REL" "$AOT_SIZE_CL_Z" "$AOT_SIZE_LLVM_ONLY" \
    "$RT_LIB_SIZE" "$ROOT_DEPS" "$AOT_DEPS" <<'PY'
import json, math, os, statistics, subprocess, sys, time

(root, out_dir, work_dir, negu_bin, aot_bin, rt_lib,
 negu_cli_sz, aot_cl_rel_sz, aot_cl_z_sz, aot_ll_only_sz,
 rt_lib_sz, root_deps, aot_deps) = sys.argv[1:]

rss_run = os.path.join(work_dir, "rss-run")
workloads = [
    ("startup", 30),
    ("fibonacci", 10),
    ("arithmetic-loop", 10),
    ("string-build", 10),
    ("array-ops", 10),
    ("object-shapes", 10),
    ("closures", 10),
    ("app-bundle", 10),
]

def stats(samples):
    s = sorted(samples)
    med = statistics.median(s)
    sd = statistics.stdev(s) if len(s) > 1 else 0.0
    p95 = s[round((len(s) - 1) * 0.95)]
    p99 = s[round((len(s) - 1) * 0.99)]
    return {"median": med, "stdev": sd, "p95": p95, "p99": p99, "min": s[0], "max": s[-1], "raw": samples}

def run_measured(cmd, n_runs, warmup=1):
    stat_file = os.path.join(work_dir, "stat.txt")
    last_out = None
    for _ in range(warmup):
        p = subprocess.run([rss_run, stat_file] + cmd, capture_output=True, text=True, check=True)
        last_out = p.stdout
    times_ms = []
    rss_kib = []
    parent_kib = 0
    for _ in range(n_runs):
        p = subprocess.run([rss_run, stat_file] + cmd, capture_output=True, text=True, check=True)
        kv = dict(line.split("=", 1) for line in open(stat_file).read().strip().splitlines())
        assert int(kv["exit_code"]) == 0, f"fallo {cmd}: exit={kv['exit_code']} stderr={p.stderr}"
        times_ms.append(int(kv["wall_ns"]) / 1e6)
        rss_kib.append(int(kv["maxrss_kib"]))
        parent_kib = max(parent_kib, int(kv["parent_maxrss_kib"]))
        last_out = p.stdout
    return {
        "time_ms": stats(times_ms),
        "rss_kib": stats(rss_kib),
        "parent_maxrss_kib": parent_kib,
        "stdout": last_out,
    }

def measure_compile(js_path, backend, opt, out_bin, out_obj):
    # 1 warmup + 5 mediciones de compilación (.js -> ejecutable nativo).
    cmd = [aot_bin, "build", js_path, "--backend", backend, "--opt", opt,
           "--emit-obj", out_obj, "--rt-lib", rt_lib, "-o", out_bin]
    subprocess.run(cmd, capture_output=True, check=True)
    times = []
    for _ in range(5):
        t0 = time.perf_counter_ns()
        subprocess.run(cmd, capture_output=True, check=True)
        times.append((time.perf_counter_ns() - t0) / 1e6)
    return {
        "compile_ms": stats(times),
        "obj_bytes": os.path.getsize(out_obj),
        "bin_bytes": os.path.getsize(out_bin),
    }

results = {
    "meta": {
        "negu_cli_bytes": int(negu_cli_sz),
        "negu_aot_cranelift_release_bytes": int(aot_cl_rel_sz),
        "negu_aot_cranelift_release_size_bytes": int(aot_cl_z_sz),
        "negu_aot_llvm_only_release_bytes": int(aot_ll_only_sz),
        "libnegu_aot_rt_bytes": int(rt_lib_sz),
        "root_cargo_lock_external_deps": int(root_deps),
        "aot_cargo_lock_external_deps": int(aot_deps),
    },
    "workloads": {},
}

for name, n_runs in workloads:
    js_path = os.path.join(root, "benchmarks", "workloads", f"{name}.js")
    nbc_path = os.path.join(work_dir, f"{name}.nbc")
    subprocess.run([negu_bin, "build", js_path, "--target", "bytecode", "--strip-debug", "-o", nbc_path], check=True)
    print(f"[aot-bench] {name} (n={n_runs})...", flush=True)
    row = {"nbc_bytes": os.path.getsize(nbc_path)}

    # Línea base: Negu T1 (@nbc)
    t1 = run_measured([negu_bin, "run", nbc_path], n_runs)
    row["t1_nbc"] = t1
    ref_out = t1["stdout"]

    for label, backend, opt in [
        ("cranelift_O2", "cranelift", "2"),
        ("llvm_O2", "llvm", "2"),
        ("llvm_O3", "llvm", "3"),
    ]:
        out_bin = os.path.join(work_dir, f"{name}_{label}")
        out_obj = os.path.join(work_dir, f"{name}_{label}.o")
        cinfo = measure_compile(js_path, backend, opt, out_bin, out_obj)
        rinfo = run_measured([out_bin], n_runs)
        assert rinfo["stdout"] == ref_out, f"divergencia {label} en {name}: {rinfo['stdout']!r} vs {ref_out!r}"
        row[label] = {**cinfo, **rinfo}
    results["workloads"][name] = row

with open(os.path.join(out_dir, "aot_compare.json"), "w") as f:
    json.dump(results, f, indent=2)

# Resumen legible
print("\n=== TAMAÑOS Y DEPENDENCIAS ===")
m = results["meta"]
print(f"negu (CLI release): {m['negu_cli_bytes']} B | root Cargo.lock deps: {m['root_cargo_lock_external_deps']}")
print(f"negu-aot (Cranelift release): {m['negu_aot_cranelift_release_bytes']} B | release-size: {m['negu_aot_cranelift_release_size_bytes']} B")
print(f"negu-aot (LLVM-only release): {m['negu_aot_llvm_only_release_bytes']} B | libnegu_aot_rt.a: {m['libnegu_aot_rt_bytes']} B")
print(f"backends/negu-aot/Cargo.lock deps: {m['aot_cargo_lock_external_deps']}")

print("\n=== EJECUCIÓN (mediana ms / RSS MiB) ===")
for name, _ in workloads:
    r = results["workloads"][name]
    def fmt(key):
        d = r[key]
        return f"{d['time_ms']['median']:.2f}ms ({d['rss_kib']['median']/1024:.2f}MiB)"
    print(f"{name:16s} | T1={fmt('t1_nbc'):20s} | CL-O2={fmt('cranelift_O2'):20s} | LL-O2={fmt('llvm_O2'):20s} | LL-O3={fmt('llvm_O3'):20s}")

print("\n=== COMPILACIÓN (.js -> bin, mediana ms) Y TAMAÑO .o / bin ===")
for name, _ in workloads:
    r = results["workloads"][name]
    def cfmt(key):
        d = r[key]
        return f"{d['compile_ms']['median']:.1f}ms (o={d['obj_bytes']}B, bin={d['bin_bytes']}B)"
    print(f"{name:16s} | CL-O2={cfmt('cranelift_O2')} | LL-O2={cfmt('llvm_O2')} | LL-O3={cfmt('llvm_O3')}")
PY
