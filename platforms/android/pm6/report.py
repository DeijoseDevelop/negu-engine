"""Resumen descriptivo del piloto. No mezcla procesos independientes."""
import csv
import math
import statistics
import sys
from pathlib import Path


def require(ok, path):
    if not ok:
        raise ValueError(f"Evidencia incompleta o inválida en {path}")


def summary(values):
    data = sorted(values)
    def percentile(p):
        return data[math.ceil(len(data) * p) - 1]
    return statistics.median(data), percentile(.75) - percentile(.25), percentile(.95), percentile(.99)


def read(folder, name):
    path = folder / f"{name}.csv"
    lines = (folder / f"{name}.log").read_text().splitlines()
    require("OK (1 test)" in lines, path)
    require(path.read_text().splitlines() == [s[4:] for s in lines if s.startswith("PM6,")], path)
    with path.open() as stream:
        return [(tag, list(map(int, fields))) for tag, *fields in csv.reader(stream)]


def report(folder):
    metrics = "engine_ns load_nbc_ns context_ns install_ns first_invoke_ns c100_ns gc_ns heap_bytes finalizers jni100_ns control_ns session_ns".split()
    result = []
    for variant in ("runtime", "compiler"):
        for process in range(1, 4):
            name = f"{variant}-timings{process}"
            rows = read(folder, name)
            require(len(rows) == 102 and rows[0][0] == "before" and rows[1][0] == "first", name)
            require(len(rows[0][1]) == 3 and len(rows[1][1]) == 4 and rows[1][1][0] > 0, name)
            for index, (tag, values) in enumerate(rows[2:]):
                require(tag == "time" and len(values) == 13 and values[0] == index
                        and values[9] == 1 and min(values[1:]) >= 0, name)
            for i, metric in enumerate(metrics, 1):
                result.append([name, metric, 100, *summary([v[i] for _, v in rows[2:]])])
        name = f"{variant}-memory"
        rows = read(folder, name)
        require(len(rows) == 29, name)
        for i, (tag, v) in enumerate(rows[:18]):
            require(tag == "contexts" and len(v) == 8 and v[0] == i // 3
                    and v[1] == (1, 2, 10)[(i // 3 + i % 3) % 3], name)
        for count in (1, 2, 10):
            for offset, metric in enumerate(("java_bytes", "native_bytes", "pss_kib")):
                deltas = [v[5+offset] - v[2+offset] for _, v in rows[:18] if v[1] == count]
                result.append([name, f"delta_{count}_{metric}", 6, *summary(deltas)])
        for index, (tag, v) in enumerate(rows[18:]):
            require(tag == "batch" and len(v) == 7 and v[:4] == [index, 0, 0, 0], name)
    with (folder / "summary.csv").open("w") as stream:
        writer = csv.writer(stream)
        writer.writerow(["series", "metric", "n", "median", "iqr", "p95", "p99"])
        writer.writerows(result)
    print(f"Series verificadas en {folder}")


if __name__ == "__main__":
    report(Path(sys.argv[1]))
