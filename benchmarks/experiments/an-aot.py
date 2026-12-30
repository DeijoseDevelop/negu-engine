"""Auditoría AN4 en Linux bajo scripts/limit-load.sh, desde la raíz."""

import json
import os
import statistics
import subprocess
import time
from pathlib import Path

out = Path("benchmarks/results/al-ao/aot")
out.mkdir(exist_ok=True, parents=True)
backend = Path("backends/negu-aot/target/release")
cli = "target/release/negu"
subprocess.run(["cargo", "build", "--locked", "--release", "-p", "negu-cli"], check=True)
subprocess.run(
    ["cargo", "build", "--locked", "--release", "--manifest-path", "backends/negu-aot/Cargo.toml"],
    check=True,
)
wrapper = out / "measure-cc"
wrapper.write_text(
    """#!/usr/bin/env python3
import os, subprocess, sys, time
start = time.perf_counter_ns()
subprocess.run(["cc", *sys.argv[1:]], check=True)
with open(os.environ["LINK_TIME"], "w") as f:
    print(time.perf_counter_ns()-start, file=f)
"""
)
wrapper.chmod(0o755)
workloads = (
    "startup fibonacci arithmetic-loop string-build array-ops object-shapes closures app-bundle"
)


def measure(cmd, expected):
    start = time.perf_counter_ns()
    result = subprocess.check_output(cmd)
    elapsed = time.perf_counter_ns() - start
    if result != expected:
        raise ValueError((cmd, result, expected))
    return elapsed


with (out / "samples.jsonl").open("w") as stream:
    for name in workloads.split():
        image = out / (name + ".nbc")
        subprocess.run(
            [
                cli,
                "build",
                f"benchmarks/workloads/{name}.js",
                "--target",
                "bytecode",
                "--strip-debug",
                "-o",
                image,
            ],
            check=True,
        )
        expected = subprocess.check_output([cli, "run", image, "--tier", "t0"])
        baseline = [cli, "run", image, "--tier", "t1"]
        for kind in ("llvm", "cranelift"):
            binary = out / f"{name}-{kind}"
            report = binary.with_suffix(".json")
            link = binary.with_suffix(".link")
            start = time.perf_counter_ns()
            subprocess.run(
                [
                    backend / "negu-aot",
                    "build",
                    image,
                    "--backend",
                    kind,
                    "--opt",
                    "2",
                    "--emit-obj",
                    binary.with_suffix(".o"),
                    "--rt-lib",
                    backend / "libnegu_aot_rt.a",
                    "--report-json",
                    report,
                    "-o",
                    binary,
                ],
                check=True,
                env=dict(os.environ, CC=str(wrapper), LINK_TIME=str(link)),
            )
            build = time.perf_counter_ns() - start
            meta = json.loads(report.read_text())
            if meta["fallback_fns"] or meta["native_fns"] != meta["total_fns"]:
                raise ValueError(report)
            samples = []
            for i in range(6):
                cmds = [baseline, [binary]]
                order = -1 if i % 2 else 1
                pair = [measure(c, expected) for c in cmds[::order]][::order]
                if i:
                    samples.append(pair)
            gain = statistics.median(a - b for a, b in samples)
            print(
                json.dumps(
                    dict(
                        workload=name,
                        backend=kind,
                        build_ns=build,
                        link_ns=int(link.read_text()),
                        binary_bytes=binary.stat().st_size,
                        native=meta["native_fns"],
                        pairs_ns=samples,
                        break_even=1 + (build - 1) // gain if gain > 0 else None,
                    )
                ),
                file=stream,
                flush=True,
            )
