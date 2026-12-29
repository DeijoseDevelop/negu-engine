#!/usr/bin/env python3
"""Experimentos controlados de R5 fuera de benchmarks/workloads/.

Contrasta tres hipótesis (closures, arithmetic-loop, fibonacci) más controles
de arranque y de objetos/prototipos, midiendo tiempo de pared (vía rss-run) e
instrucciones dinámicas de bytecode (vía vm_work_profile --eval-file o negu).
"""
import argparse
import hashlib
import json
import os
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

VARIANTS = {
    # --- Hipótesis 1: closures ---
    "closures_full": """
function counter(step) {
  var value = 0;
  return function () {
    value += step;
    return value;
  };
}
var counters = [];
for (var i = 0; i < 1000; i++) {
  counters.push(counter(i % 7 + 1));
}
var checksum = 0;
for (var round = 0; round < 500; round++) {
  for (var c = 0; c < counters.length; c++) {
    checksum += counters[c]() % 13;
  }
}
print(checksum);
""",
    "closures_create_only": """
function counter(step) {
  var value = 0;
  return function () {
    value += step;
    return value;
  };
}
var counters = [];
for (var i = 0; i < 1000; i++) {
  counters.push(counter(i % 7 + 1));
}
print(counters.length);
""",
    "closures_local_loop": """
function main() {
  function counter(step) {
    var value = 0;
    return function () {
      value += step;
      return value;
    };
  }
  var counters = [];
  for (var i = 0; i < 1000; i++) {
    counters.push(counter(i % 7 + 1));
  }
  var checksum = 0;
  for (var round = 0; round < 500; round++) {
    for (var c = 0; c < counters.length; c++) {
      checksum += counters[c]() % 13;
    }
  }
  return checksum;
}
print(main());
""",
    "closures_direct_call_capture": """
function main() {
  var value = 0;
  var step = 3;
  function inc() {
    value += step;
    return value;
  }
  var checksum = 0;
  for (var i = 0; i < 500000; i++) {
    checksum += inc() % 13;
  }
  return checksum;
}
print(main());
""",
    "closures_direct_readonly_capture": """
function main() {
  var step = 3;
  function f(x) {
    return x + step;
  }
  var checksum = 0;
  for (var i = 0; i < 500000; i++) {
    checksum += f(i) % 13;
  }
  return checksum;
}
print(main());
""",
    "closures_direct_no_capture": """
function main() {
  function f(x) {
    return x + 3;
  }
  var checksum = 0;
  for (var i = 0; i < 500000; i++) {
    checksum += f(i) % 13;
  }
  return checksum;
}
print(main());
""",
    # --- Hipótesis 2: arithmetic-loop (10M iteraciones) ---
    "arith_global": """
var acc = 0;
for (var i = 0; i < 10000000; i++) {
  acc += (i * 3 + 7) % 5;
}
print(acc);
""",
    "arith_local": """
function run() {
  var acc = 0;
  for (var i = 0; i < 10000000; i++) {
    acc += (i * 3 + 7) % 5;
  }
  return acc;
}
print(run());
""",
    "arith_captured": """
function make() {
  var acc = 0;
  var i = 0;
  return function () {
    for (i = 0; i < 10000000; i++) {
      acc += (i * 3 + 7) % 5;
    }
    return acc;
  };
}
print(make()());
""",
    # --- Hipótesis 3: fibonacci (resultado 317811) ---
    "fib_recursive": """
function fib(n) {
  if (n < 2) return n;
  return fib(n - 1) + fib(n - 2);
}
print(fib(28));
""",
    "fib_direct_calls": """
function leaf(n) {
  return n < 2 ? n : (n + 1) % 7;
}
function run() {
  var s = 0;
  for (var i = 0; i < 1028457; i++) {
    s += leaf(i);
  }
  return s;
}
print(run());
""",
    "fib_iterative": """
function fib(n) {
  var a = 0, b = 1;
  for (var i = 0; i < n; i++) {
    var t = a + b;
    a = b;
    b = t;
  }
  return a;
}
print(fib(28));
""",
    # --- Control: arranque ---
    "ctrl_startup_empty": """
""",
    "ctrl_startup_expr": """
var x = 1 + 2;
print(x);
""",
    # --- Control: objetos y prototipos (200 000 accesos) ---
    "ctrl_obj_mono_1": """
function run() {
  var o = { a: 1, b: 2 };
  var s = 0;
  for (var i = 0; i < 200000; i++) {
    s += o.a + o.b;
  }
  return s;
}
print(run());
""",
    "ctrl_obj_poly_2": """
function run() {
  var a = { x: 1, y: 2 };
  var b = { y: 2, x: 1 };
  var arr = [a, b];
  var s = 0;
  for (var i = 0; i < 200000; i++) {
    var o = arr[i & 1];
    s += o.x + o.y;
  }
  return s;
}
print(run());
""",
    "ctrl_obj_poly_4": """
function run() {
  var arr = [
    { x: 1, a: 0 },
    { a: 0, x: 2 },
    { b: 0, x: 3 },
    { c: 0, d: 0, x: 4 }
  ];
  var s = 0;
  for (var i = 0; i < 200000; i++) {
    s += arr[i & 3].x;
  }
  return s;
}
print(run());
""",
    "ctrl_obj_mega_8": """
function run() {
  var arr = [
    { x: 1, p0: 0 },
    { p0: 0, x: 2 },
    { p1: 0, x: 3 },
    { p2: 0, x: 4 },
    { p3: 0, x: 5 },
    { p4: 0, x: 6 },
    { p5: 0, x: 7 },
    { p6: 0, x: 8 }
  ];
  var s = 0;
  for (var i = 0; i < 200000; i++) {
    s += arr[i & 7].x;
  }
  return s;
}
print(run());
""",
    "ctrl_obj_dict": """
function run() {
  var o = { x: 1 };
  for (var k = 0; k < 100; k++) {
    o["k" + k] = k;
  }
  delete o.k50;
  var s = 0;
  for (var i = 0; i < 200000; i++) {
    s += o.x;
  }
  return s;
}
print(run());
""",
    "ctrl_obj_proto3": """
function run() {
  var p0 = { x: 7 };
  var p1 = Object.create(p0);
  var p2 = Object.create(p1);
  var o = Object.create(p2);
  var s = 0;
  for (var i = 0; i < 200000; i++) {
    s += o.x;
  }
  return s;
}
print(run());
""",
}


def run_rss(shim: Path, argv: list[str], stat_path: Path):
    r = subprocess.run([str(shim), str(stat_path), *argv], capture_output=True, text=True, check=False)
    kv = {}
    if stat_path.exists():
        for line in stat_path.read_text().splitlines():
            if "=" in line:
                k, v = line.split("=", 1)
                kv[k] = int(v)
    return {
        "ok": r.returncode == 0 and kv.get("exit_code", 1) == 0 and kv.get("term_sig", 1) == 0,
        "wall_ns": kv.get("wall_ns", 0),
        "maxrss_kib": kv.get("maxrss_kib", 0),
        "stdout": r.stdout.strip(),
        "stderr": r.stderr.strip()[:200],
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--warmup", type=int, default=1)
    ap.add_argument("--negu", default=str(ROOT / "target/release/negu"))
    ap.add_argument("--nano", default=str(ROOT / "target/release/examples/nano"))
    ap.add_argument("--full", default=str(ROOT / "target/lab-full/release/negu"))
    ap.add_argument("--qjs-bcrun", default=str(ROOT / "benchmarks/vendor/quickjs-ng/build/qjs-bcrun"))
    ap.add_argument("--qjsc", default=str(ROOT / "benchmarks/vendor/quickjs-ng/build/qjsc"))
    ap.add_argument("--mqjs", default=str(ROOT / "benchmarks/vendor/mquickjs/src/mqjs"))
    ap.add_argument("--shim", default=str(ROOT / "benchmarks/vendor/tools/rss-run"))
    args = ap.parse_args()

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    shim = Path(args.shim)
    results = {}

    with tempfile.TemporaryDirectory(prefix="negu-r5-") as td:
        td_path = Path(td)
        stat_path = td_path / "stat.kv"
        for name, src in VARIANTS.items():
            js_path = td_path / f"{name}.js"
            nbc_path = td_path / f"{name}.nbc"
            qjs_bc = td_path / f"{name}.qjs.bc"
            mqjs_bc = td_path / f"{name}.mqjs.bc"
            js_path.write_text(src, encoding="utf-8")
            sha = hashlib.sha256(src.encode("utf-8")).hexdigest()

            subprocess.run(
                [args.negu, "build", str(js_path), "--target", "bytecode", "-o", str(nbc_path)],
                check=True, capture_output=True, text=True,
            )
            nbc_bytes = nbc_path.stat().st_size
            qjs_ok = subprocess.run(
                [args.qjsc, "-b", "-s", "-o", str(qjs_bc), str(js_path)],
                check=False, capture_output=True, text=True,
            ).returncode == 0
            mqjs_ok = subprocess.run(
                [args.mqjs, "-o", str(mqjs_bc), str(js_path)],
                check=False, capture_output=True, text=True,
            ).returncode == 0

            # Measure instructions via negu --profile-json (1 run)
            prof_path = td_path / f"{name}.prof.json"
            insns = None
            pr = subprocess.run(
                [args.negu, "run", str(nbc_path), "--tier", "t1", "--budget", "500000000", "--profile-json", str(prof_path)],
                check=False, capture_output=True, text=True,
            )
            if pr.returncode == 0 and prof_path.exists():
                pdata = json.loads(prof_path.read_text())
                insns = pdata.get("sampling", {}).get("instructions_executed")

            targets = [
                ("nano_t0", [args.nano, str(nbc_path)]),
                ("core_t0", [args.negu, "run", str(nbc_path), "--tier", "t0"]),
                ("core_t1", [args.negu, "run", str(nbc_path), "--tier", "t1"]),
                ("full_t1", [args.full, "run", str(nbc_path), "--tier", "t1"]),
            ]
            if qjs_ok:
                targets.append(("quickjs_ng", [args.qjs_bcrun, str(qjs_bc)]))
            if mqjs_ok:
                targets.append(("mquickjs", [args.mqjs, "--memory-limit", "64M", "-b", str(mqjs_bc)]))

            entry = {
                "sha256": sha,
                "nbc_bytes": nbc_bytes,
                "instructions_executed_t1": insns,
                "engines": {},
            }
            for eng_name, argv in targets:
                if not Path(argv[0]).exists():
                    continue
                n_runs = max(args.runs, 15) if name.startswith("ctrl_startup") else args.runs
                for _ in range(args.warmup):
                    run_rss(shim, argv, stat_path)
                samples = [run_rss(shim, argv, stat_path) for _ in range(n_runs)]
                valid = [s for s in samples if s["ok"]]
                if not valid:
                    entry["engines"][eng_name] = {"ok": False, "error": samples[0]["stderr"]}
                    continue
                walls = [s["wall_ns"] for s in valid]
                rss = [s["maxrss_kib"] for s in valid]
                stdouts = sorted({s["stdout"] for s in valid})
                entry["engines"][eng_name] = {
                    "ok": len(valid) == len(samples) and len(stdouts) == 1,
                    "n": len(valid),
                    "median_ns": int(statistics.median(walls)),
                    "min_ns": min(walls),
                    "max_ns": max(walls),
                    "median_rss_kib": int(statistics.median(rss)),
                    "stdout": stdouts[0] if len(stdouts) == 1 else f"MISMATCH:{stdouts}",
                }
            # Cross-check stdout across engines
            outs = {k: v["stdout"] for k, v in entry["engines"].items() if v.get("ok")}
            entry["stdout_consistent"] = len(set(outs.values())) <= 1
            results[name] = entry
            print(f"{name:32s} insns={str(insns):>10s} consistent={entry['stdout_consistent']} " +
                  " ".join(f"{k}={v['median_ns']/1e6:.2f}ms" for k, v in entry["engines"].items() if v.get("ok")), flush=True)

    payload = {
        "timestamp_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "runs": args.runs,
        "warmup": args.warmup,
        "variants": results,
    }
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path}")


if __name__ == "__main__":
    main()

