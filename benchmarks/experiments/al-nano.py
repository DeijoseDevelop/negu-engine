"""Cribado AL1/AL2 en un árbol temporal, sin modificar el núcleo."""

import json
import resource
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

out = Path("benchmarks/results/al-ao/nano")
out.mkdir(parents=True, exist_ok=True)
bins = Path("benchmarks/results/ak-final/bins")
workloads = "startup arithmetic-loop fibonacci object-shapes array-ops string-build".split()


def replace(path, old, new, count=1):
    text = path.read_text()
    if text.count(old) != count:
        raise ValueError((path, old))
    path.write_text(text.replace(old, new))


def small_stack():
    resource.setrlimit(resource.RLIMIT_STACK, (1024 * 1024, 1024 * 1024))


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    for path in ("crates", "benchmarks/lab", "conformance/test262-runner"):
        shutil.copytree(path, root / path)
    for path in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(path, root)
    vm = root / "crates/negu-vm/src/lib.rs"
    ctx = vm.with_name("context.rs")
    for variant in ("reserve", "single"):
        if variant == "reserve":
            replace(ctx, "if MODERN { 512 } else { 256 }", "if MODERN { 512 } else { 192 }")
        else:
            shutil.copy("crates/negu-vm/src/context.rs", ctx)
            replace(vm, "if self.ctx.has_step_hooks() {", "if NANO || self.ctx.has_step_hooks() {")
            for spaces in (16, 24):
                guard = "if !HOOKS\n" + " " * (spaces + 4) + "&& (budget & 0xFF)"
                replace(vm, guard, guard.replace("!HOOKS", "(!HOOKS || (NANO && !step_hooks))"))
            replace(
                vm,
                "if !HOOKS && (budget & 0xFF)",
                "if (!HOOKS || (NANO && !step_hooks)) && (budget & 0xFF)",
            )
        for profile in ("release", "release-size"):
            subprocess.run(
                [
                    "cargo",
                    "build",
                    "--locked",
                    "--profile",
                    profile,
                    "-p",
                    "negu-engine",
                    "--no-default-features",
                    "--features",
                    "nano",
                    "--example",
                    "minimal_host",
                ],
                cwd=root,
                check=True,
            )
            path = root / "target" / profile / "examples/minimal_host"
            shutil.copy(path, out / (variant + "-" + profile))
            if profile == "release":
                subprocess.run(
                    ["bash", "benchmarks/experiments/check-nano-symbols.sh", path], check=True
                )

with (out / "samples.jsonl").open("w") as stream:
    for name in workloads:
        image = out / (name + ".nbc")
        subprocess.run(
            [
                bins / "negu",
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
        runners = [bins / "mh-nano", out / "reserve-release", out / "single-release"]
        reference = subprocess.check_output([runners[0], image])
        for i in range(18 if name == "startup" else 3):
            for runner in runners[i % 3 :] + runners[: i % 3]:
                start = time.perf_counter_ns()
                result = subprocess.check_output([runner, image], preexec_fn=small_stack)
                ns = time.perf_counter_ns() - start
                if result != reference:
                    raise ValueError((name, runner))
                print(
                    json.dumps(dict(workload=name, variant=runner.name, round=i, wall_ns=ns)),
                    file=stream,
                    flush=True,
                )
