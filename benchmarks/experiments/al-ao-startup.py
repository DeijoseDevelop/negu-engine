"""Diagnóstico Linux. Ejecutar desde la raíz bajo scripts/limit-load.sh."""

import json
import subprocess
import time
from pathlib import Path

out = Path("benchmarks/results/al-ao")
bins = Path("benchmarks/results/ak-final/bins")
qjs = Path("benchmarks/vendor/quickjs-ng/build")
src = "benchmarks/workloads/startup.js"
nbc = out / "startup.nbc"
qbc = out / "startup.qbc"
subprocess.run(
    [bins / "negu", "build", src, "--target", "bytecode", "--strip-debug", "-o", nbc], check=True
)
subprocess.run([qjs / "qjsc", "-b", "-s", "-o", qbc, src], check=True)
commands = {
    "cli": [bins / "negu", "run", nbc],
    "runtime": ["target/release/examples/minimal_host", nbc],
    "qjs": [qjs / "qjs-bcrun", qbc],
}
for profile in ["nano", "core", "full"]:
    commands[profile] = [bins / ("mh-" + profile), nbc]
    probe = bins / ("phase_bench-full" if profile == "full" else "phase_bench")
    commands[profile + "_noop"] = [probe, "--noop"]
    commands[profile + "_phases"] = [
        probe,
        "--profile",
        profile,
        "--tier",
        "t0" if profile == "nano" else "t1",
        "--nbc",
        nbc,
        "--single-shot",
    ]
probe = "benchmarks/vendor/tools/qjs-phase-bench"
commands["qjs_noop"] = [probe, "--noop"]
commands["qjs_phases"] = [probe, "--file", qbc, "--mode", "bytecode", "--single-shot"]
reference = subprocess.check_output(commands["cli"])
with (out / "startup.jsonl").open("w") as f:
    for i in range(100):
        order = list(commands)
        if i % 2:
            order.reverse()
        for key in order:
            start = time.perf_counter_ns()
            result = subprocess.check_output(commands[key])
            wall = time.perf_counter_ns() - start
            row = dict(sample=i, case=key, wall_ns=wall)
            if key.endswith("_phases"):
                row["phases"] = json.loads(result)
            elif not key.endswith("_noop") and result != reference:
                raise ValueError((key, result, reference))
            print(json.dumps(row), file=f)
