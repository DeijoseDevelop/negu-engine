#!/usr/bin/env python3
"""Resume el CSV de interop_bench: mediana, p95 y p99 de ns por operación."""
import statistics
import sys

rows = {}
for line in sys.stdin:
    line = line.strip()
    if not line or "," not in line or line.startswith("heap_"):
        if line.startswith("heap_"):
            print(line)
        continue
    op, sample, iters, ns, size = line.split(",")
    rows.setdefault(op, []).append((int(iters), float(ns), int(size)))

def percentile(values, p):
    ordered = sorted(values)
    idx = min(len(ordered) - 1, max(0, int(round((p / 100.0) * (len(ordered) - 1)))))
    return ordered[idx]

print("op,mediana_ns,mad_ns,p95_ns,p99_ns,mediana_MiB_s")
for op in sorted(rows):
    per = []
    throughput = []
    size = rows[op][0][2]
    for iters, ns, _ in rows[op]:
        ns_op = ns / iters
        per.append(ns_op)
        if size:
            total_bytes = iters * size
            throughput.append(total_bytes / 1048576.0 / (ns / 1e9))
    med = statistics.median(per)
    mad = statistics.median(abs(v - med) for v in per)
    tput = statistics.median(throughput) if throughput else 0.0
    print(f"{op},{med:.2f},{mad:.2f},{percentile(per,95):.2f},{percentile(per,99):.2f},{tput:.1f}")
