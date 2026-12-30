"""Diagnóstico AB/BA de CPU de procesos Nano. No sustituye las cargas completas."""
import hashlib
import json
import random
import resource
import statistics
import subprocess
import sys
from pathlib import Path


def cpu_us():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return round(1e6 * (usage.ru_utime + usage.ru_stime))


def sample(binary, image, expected):
    start = cpu_us()
    output = subprocess.check_output([binary, image])
    duration = cpu_us() - start
    if output != expected or not output or duration <= 0:
        raise ValueError((binary, image, output, expected, duration))
    return duration


def main(root, session, *variants):
    seed = {"s1": 0x414B0201, "s2": 0x414B0202}[session]
    rng = random.Random(seed)
    output = root / session
    output.mkdir()
    rows = []
    base = root / "base"
    for case, pattern, replacement in [
        ("arithmetic-loop", "10000000", "400000"),
        ("richards", "ITERATIONS = 100;", "ITERATIONS = 3;"),
        ("deltablue", "ITERATIONS = 100;", "ITERATIONS = 3;"),
        ("string-build", None, None),
        ("startup", None, None),
    ]:
        src = Path(f"benchmarks/workloads/{case}.js").read_text()
        if pattern:
            if src.count(pattern) != 1:
                raise ValueError(case)
            src = src.replace(pattern, replacement)
        js = output / f"{case}.js"
        image = js.with_suffix(".nbc")
        js.write_text(src)
        expected = subprocess.check_output(["benchmarks/vendor/quickjs-ng/build/qjs", js])
        subprocess.run([base / "negu", "build", js, "--target", "bytecode", "-o", image], check=True)
        for variant in variants:
            endpoints = [base / "nano", root / variant / "nano"]
            for binary in endpoints:
                sample(binary, image, expected)
            orders = [0, 1] * (50 if case == "startup" else 15)
            rng.shuffle(orders)
            pairs = []
            for order in orders:
                pair = [0, 0]
                for i in (order, 1 - order):
                    pair[i] = sample(endpoints[i], image, expected)
                pairs.append(pair)
            name = f"{case}-{variant}"
            rows.append(dict(name=name, metric="cpu_us", pairs=pairs, orders=orders,
                             oracle=expected.decode().strip(),
                             image=hashlib.sha256(image.read_bytes()).hexdigest()))
            (output / "raw.json").write_text(json.dumps(rows))
            left, right = map(statistics.median, zip(*pairs))
            print(session, name, left, right, round(right/left, 4), flush=True)
    subprocess.run(["benchmarks/results/ah-ak/base/negu-lab", "analyze-pairs", "--seed",
                    hex(seed), "--input", output / "raw.json", "--out", output / "summary.json"],
                   check=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]), *sys.argv[2:])
