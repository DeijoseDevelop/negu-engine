"""P3/P4. Ejecutar con negu-lab promotion-cost bajo scripts/limit-load.sh."""
import csv
import hashlib
import json
import os
import platform
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
JIT = ROOT / "backends/negu-jit/target/release/examples/cost"
WINDOWS = os.name == "nt"
if WINDOWS:
    JIT = JIT.with_suffix(".exe")
AOT = ROOT / "backends/negu-aot/target/release"
CASES = {"cold-call": "42", "tiny-calls": "100000", "type-switch": "55000|45000",
         "arithmetic-calls": "20000000", "fibonacci": "317811",
         "app-bundle": "426718", "arithmetic-loop": "20000000"}
MODES = ["t1", "off", "forced", "auto"]


def output(*cmd):
    return subprocess.check_output(cmd, cwd=ROOT, text=True).strip()


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def execute(directory, case, round_id):
    # Cuadrado latino balanceado. La primera ronda sirve de calentamiento.
    order = [MODES[(round_id + offset) % 4] for offset in (0, 1, 3, 2)]
    reference = None
    for mode in order:
        stem = directory / f"{case}-{round_id}-{mode}"
        with stem.with_suffix(".csv").open("x") as stream:
            command = [JIT, case, mode]
            if not WINDOWS:
                command = ["/usr/bin/time", "-f", "%M", "-o", stem.with_suffix(".rss"), *command]
            subprocess.run(command, check=True, stdout=stream)
        with stem.with_suffix(".csv").open() as stream:
            next(stream)
            next(stream)
            budget = [int(row["budget_used"]) for row in csv.DictReader(stream)]
        if not budget or (reference is not None and reference != budget):
            raise ValueError(f"Cuota distinta en {stem}")
        reference = budget


def aot(directory, case, runs):
    # El proceso AOT ejecuta el programa JS completo. Se informa por separado.
    exe = directory / case
    start = time.perf_counter_ns()
    subprocess.run([AOT / "negu-aot", "build", ROOT / f"benchmarks/workloads/{case}.js",
                    "-o", exe, "--backend", "llvm", "--opt", "2", "--rt-lib",
                    AOT / "libnegu_aot_rt.a", "--report-json", exe.with_suffix(".json")], check=True)
    build = time.perf_counter_ns() - start
    size = exe.stat().st_size
    samples = []
    for i in range(runs + 1):
        start = time.perf_counter_ns()
        value = output(exe)
        elapsed = time.perf_counter_ns() - start
        if value != CASES[case]:
            raise ValueError((case, value))
        if i:
            samples.append(elapsed)
    exe.unlink()
    return {"compile_link_ns": build, "file_bytes": size, "process_ns": samples}


def measure():
    os.chdir(ROOT)
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S.%fZ")
    directory = ROOT / "benchmarks/results" / ("p-cost-" + stamp)
    directory.mkdir(parents=True)
    print(directory, flush=True)
    exact = [JIT, *[ROOT / f"benchmarks/workloads/{c}.js" for c in CASES]]
    if WINDOWS:
        cpu = output("pwsh", "-NoProfile", "-Command",
                     "(Get-CimInstance Win32_Processor | Select-Object -First 1).Name")
        limits = "GitHub Actions Windows, workers=1, sin cuota de CPU ni de RAM"
    else:
        exact.extend([AOT / "negu-aot", AOT / "libnegu_aot_rt.a"])
        limits = "scripts/limit-load.sh 75% 2G/3G swap=0 workers=1"
        fields = dict(line.split(":", 1) for line in Path("/proc/cpuinfo").read_text().splitlines()
                      if ":" in line)
        info = {k.strip(): v.strip() for k, v in fields.items()}
        cpu = info.get("model name") or " ".join(
            [platform.machine(), *(f"{key}={info[key]}" for key in
              ("CPU implementer", "CPU part", "CPU revision") if key in info)])
    metadata = {"base": output("git", "rev-parse", "HEAD"), "utc": stamp, "cpu": cpu,
                "platform": platform.platform(), "rustc": output("rustc", "-Vv"),
                "clang": None if WINDOWS else output("clang", "--version").splitlines()[0], "profile": "release",
                "sha256": {str(p.relative_to(ROOT)): digest(p) for p in exact},
                "limits": limits, "aot": not WINDOWS, "rss": not WINDOWS,
                "policy": "32 calls, 4 steps/byte, retire after 2 deopts",
                "decision": "median paired end saving >=5% with positive lower 95% CI; stable last quarter",
                "order": "cyclic offsets 0,1,3,2; round 0 excluded"}
    (directory / "environment.json").write_text(json.dumps(metadata, indent=2), encoding="utf-8")
    aot_rows = {}
    for case in CASES:
        runs = 30 if case == "cold-call" else 12
        print(case, runs, flush=True)
        for i in range(runs + 1):
            execute(directory, case, i)
        if WINDOWS:
            continue
        aot_rows[case] = aot(directory, case, runs)
        (directory / "aot.json").write_text(json.dumps(aot_rows, indent=2))
    return directory


if __name__ == "__main__":
    from promotion_report import summarize
    summarize(Path(sys.argv[1]) if len(sys.argv) > 1 else measure(), CASES, MODES)
