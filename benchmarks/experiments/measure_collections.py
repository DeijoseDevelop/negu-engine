"""Comparación en Linux. Ejecutar desde la raíz con scripts/limit-load.sh."""
import csv
import hashlib
import itertools
import json
from pathlib import Path
import platform
import random
import resource
import statistics
import subprocess
import sys
import time

ENGINES = {
    "negu": ["target/release/negu", "run"],
    "quickjs": ["benchmarks/vendor/quickjs-ng/build/qjs"],
    "hermes": ["benchmarks/vendor/hermes/build/bin/hermes"],
}
SOURCE = Path(__file__).with_name("collections.js").read_text()
EXPECTED = b"64000 2047968000"
ROOT = Path("benchmarks/results/collections")


def workload(case, kind):
    src = "\n".join(line for line in SOURCE.splitlines()
                    if not line.startswith("check(") or line.startswith("check(new " + case))
    if kind == "integers":
        return src
    if kind == "strings":
        expr = "'key' + i"
    elif kind == "objects":
        expr = "{i:i}"
    else:
        expr = "(i * 7919) % n"
    src = src.replace("let sum = 0;", "let sum = 0, keys = [];\n"
                      + "    for (let i = 0; i < n; ++i) keys.push(" + expr + ");")
    return (src.replace("c.set(i,", "c.set(keys[i],")
            .replace("c.add(i)", "c.add(keys[i])")
            .replace("c.get(i)", "c.get(keys[i])")
            .replace("c.has(i)", "c.has(keys[i])"))


def run(cmd, path):
    start_cpu = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.perf_counter_ns()
    value = subprocess.check_output([*cmd, path])
    wall = time.perf_counter_ns() - start
    end_cpu = resource.getrusage(resource.RUSAGE_CHILDREN)
    if value.strip() != EXPECTED:
        raise ValueError((cmd, path, value))
    cpu = end_cpu.ru_utime + end_cpu.ru_stime - start_cpu.ru_utime - start_cpu.ru_stime
    return wall, round(cpu * 1e9)


def measure(directory, rounds, engines):
    directory.mkdir(parents=True)
    metadata = {
        "platform": platform.platform(),
        "rustc": subprocess.getoutput("rustc -Vv"),
        "rounds": rounds,
        "commands": {name: list(map(str, cmd)) for name, cmd in engines.items()},
        "base": subprocess.getoutput("git rev-parse HEAD"),
        "sha256": {k: hashlib.sha256(Path(cmd[0]).read_bytes()).hexdigest()
                   for k, cmd in engines.items()},
    }
    (directory / "environment.json").write_text(json.dumps(metadata, indent=2))
    perms = list(itertools.permutations(engines))
    with (directory / "times.csv").open("w") as output:
        writer = csv.writer(output)
        writer.writerow(["case", "pair", "engine", "wall_ns", "cpu_ns"])
        kinds = ["integers"] if "before" in engines else ["integers", "mixed", "strings", "objects"]
        for kind in kinds:
            for name in ["Map", "Set"]:
                case = name + "-" + kind
                path = directory / (case + ".js")
                path.write_text(workload(name, kind))
                for i in range(-1, rounds):
                    for engine in perms[i % len(perms)]:
                        wall, cpu = run(engines[engine], path)
                        if i >= 0:
                            writer.writerow([case, i, engine, wall, cpu])
                    output.flush()
                print(case, flush=True)


def report(directory):
    samples = {}
    metadata = json.loads((directory / "environment.json").read_text())
    rounds = metadata["rounds"]
    engines = metadata["commands"].keys()
    with (directory / "times.csv").open() as src:
        for row in csv.DictReader(src):
            for metric in ("wall_ns", "cpu_ns"):
                data = samples.setdefault((row["case"], metric), {})
                series = data.setdefault(row["engine"], [])
                if int(row["pair"]) != len(series) or int(row[metric]) <= 0:
                    raise ValueError(row)
                series.append(int(row[metric]) / 1e6)
    if len(samples) != (4 if "before" in engines else 16):
        raise ValueError("Faltan casos de prueba")
    rng = random.Random(109)
    median = statistics.median
    for (case, metric), data in samples.items():
        if data.keys() != engines or any(len(v) != rounds for v in data.values()):
            raise ValueError("Serie incompleta")
        for name, values in data.items():
            center = median(values)
            mad = median(abs(v - center) for v in values)
            q = statistics.quantiles(values, n=100, method="inclusive")
            diff = [100 * (1 - a / b) for a, b in zip(data["negu"], values, strict=True)]
            ci = sorted(median(rng.choices(diff, k=len(diff))) for _ in range(5000))
            print(case, metric, name, len(values),
                  *(round(n, 3) for n in (center, mad, q[94], q[98], median(diff), ci[124], ci[4874])))


if __name__ == "__main__":
    dest = ROOT / sys.argv[1]
    if not dest.exists():
        if "--before" in sys.argv:
            measure(dest, 6, {"negu": ENGINES["negu"], "before": [ROOT / "before", "run"]})
        else:
            measure(dest, 30, ENGINES)
    report(dest)
