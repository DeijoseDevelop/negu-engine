"""Arranques COLD y observaciones independientes de batería en Android."""
import csv
import io
import os
import subprocess
import sys
from pathlib import Path

from report import require, summary


def cold(folder, variant):
    path = folder / f"{variant}.csv"
    with path.open() as stream:
        rows = list(csv.DictReader(stream))
    require(len(rows) == 101, path)
    previous = 0
    for index, row in enumerate(rows):
        log = folder / f"{variant}-{index}.log"
        lines = log.read_text().splitlines()
        pid = int(row["pid"])
        require(int(row["iteration"]) == index and pid > 0 and pid != previous, log)
        previous = pid
        require({"Status: ok", "LaunchState: COLD", f"OK {variant} 100/100 42",
                 f"TotalTime: {row['total_ms']}", f"WaitTime: {row['wait_ms']}"}.issubset(lines), log)
        require(any(s.startswith("READY ") and s.endswith(f" previous={42 if index else 0}")
                    for s in lines), log)
    return [int(row["total_ms"]) for row in rows]


def battery(folder, variant):
    log = folder / f"{variant}-power.log"
    lines = log.read_text().splitlines()
    require(lines.count("LaunchState: COLD") == lines.count(f"OK {variant} 100/100 42") == 10, log)
    start, load, end = [float(s.split()[0]) for s in lines if s[:1].isdigit()]
    sql = """SELECT ts/1e9 AS t, value FROM counter JOIN counter_track ON track_id=counter_track.id
             WHERE name='batt.current_ua' ORDER BY ts"""
    trace = folder / f"{variant}.trace"
    raw = subprocess.check_output([os.environ.get("TRACE_PROCESSOR", "trace_processor_shell"),
                                   "-Q", sql, trace], text=True)
    samples = [(float(r["t"]), float(r["value"])) for r in csv.DictReader(io.StringIO(raw))]
    require(samples and samples[0][0] <= start < load < end <= samples[-1][0], trace)
    return [[v for t, v in samples if a <= t < b] for a, b in ((start, load), (load, end))]


def main(folder):
    result = []
    for variant in ("runtime", "compiler"):
        launches = cold(folder, variant)
        print(variant, "primera apertura (ms)", launches[0])
        idle, active = battery(folder, variant)
        for metric, values in (("cold_ms", launches[1:]), ("idle_ua", idle), ("active_ua", active)):
            require(values, folder)
            result.append([variant, metric, len(values), *summary(values)])
    with (folder / "summary.csv").open("w") as stream:
        writer = csv.writer(stream)
        writer.writerow(["variant", "metric", "n", "median", "iqr", "p95", "p99"])
        writer.writerows(result)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
