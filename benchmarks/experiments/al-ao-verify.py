"""Comprobar cobertura y paridad de los artefactos locales de AL–AO."""

import csv
import json
from pathlib import Path

root = Path("benchmarks/results/al-ao")


def read(name):
    return json.loads((root / name).read_text())


def rows(name):
    return [json.loads(line) for line in (root / name).read_text().splitlines()]


def check(condition, detail):
    if not condition:
        raise ValueError(detail)


fixed = read("fixed.json")
if (root / "fixed-repeat.json").exists():
    repeated = read("fixed-repeat.json")
    for a, b in zip(fixed, repeated, strict=True):
        for field in a.keys() | b.keys():
            if not field.endswith("_ns"):
                check(a[field] == b[field], (a["workload"], a["buffer_kib"], field))
expected = {r["workload"] for r in fixed}
check(len(expected) == 11, "faltan cargas fijas")
for name in expected:
    points = {r["buffer_kib"]: r for r in fixed if r["workload"] == name}
    low = min(k for k, v in points.items() if v["parity"])
    check(set(points) == set(range(32, low + 1)) | {32, 64, 128, 256, 512}, name)
    check(all(r["parity"] == (r["status"] == "Ok") for r in points.values()), name)

for profile in ("nano", "core"):
    on = {r["workload"]: r for r in read(profile + "-on.json")}
    off = {r["workload"]: r for r in read(profile + "-off.json")}
    check(len(on) == 10 and set(on) == set(off), profile)
    for name, r in on.items():
        check(r["counters_enabled"] and not off[name]["counters_enabled"], name)
        check(r["instructions_executed"] == off[name]["instructions_executed"], name)
        if profile == "nano":
            check(r["tier"] == "t0" and r["tier1"]["ic_table_bytes"] == 0, name)

for session in (1, 2):
    results = read(f"am-s{session}.summary.json")
    check(len(results) == 9, session)
    for r in results:
        check(r["n_valid"] == 30 and r["n_invalid"] == 0 and r["bonferroni_m"] >= 10, r["name"])

core, full = read("core.json")["results"], read("full.json")["results"]
check(len(core) == 4 and len(full) == 20, "faltan modos")
for r in core + full:
    check(r["tier"] == "t1" and len(r["raw_ms"]) == r["runs"], r["mode"])

programs = json.loads(Path("benchmarks/workloads/persistent/manifest.json").read_text())["programs"]
oracles = {
    Path(p["file"]).stem: p["expected_oracle"]
    for p in programs
    if p["role"] == "dev" or p["file"] == "ctrl-reactivity-batch.js"
}
samples = rows("persistent/samples.jsonl")
keys = set()
for r in samples:
    check(r["oracle"] == oracles[r["program"]], r["program"])
    engine = r["profile"] if r["engine"] == "negu" else r["engine"]
    keys.add((r["program"], engine, r["sample"]))
check(
    len(samples) == 120
    and keys
    == {
        (name, engine, i)
        for name in oracles
        for engine in ("core", "full", "hermes", "quickjs-ng")
        for i in range(6)
    },
    "matriz persistente",
)

aot = rows("aot/samples.jsonl")
workloads = {r["workload"] for r in aot}
check(len(workloads) == 8 and len(aot) == 16, "matriz AOT")
for name in workloads:
    for backend in ("llvm", "cranelift"):
        report = read(f"aot/{name}-{backend}.json")
        check(report["native_fns"] == report["total_fns"] and report["fallback_fns"] == 0, name)
        check(report["opt"] == "O2" and report["backend"] == backend, name)
        row = next(r for r in aot if r["workload"] == name and r["backend"] == backend)
        check(len(row["pairs_ns"]) == 5 and 0 < row["link_ns"] < row["build_ns"], name)

lines = (root / "methods.txt").read_text().splitlines()
audit = list(csv.DictReader(lines[1 : lines.index("")]))
check(len(audit) == 16, "cobertura JS")
for r in audit:
    check(int(r["js_native_budget"]) <= int(r["js_total_budget"]), r["workload"])
    check(int(r["peak_code"]) <= 2 * 1024**2 and int(r["peak_meta"]) <= 4 * 1024**2, r["workload"])
    check(int(r["execute_ns"]) <= int(r["invoke_ns"]), r["workload"])
print("AL–AO: matrices locales y oráculos verificados")
