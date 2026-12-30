"""Generar las tablas de diagnóstico sin redondear las muestras originales."""

import json
import math
import statistics
from collections import defaultdict
from pathlib import Path

root = Path("benchmarks/results/al-ao")


def rows(path):
    with (root / path).open() as f:
        yield from map(json.loads, f)


def table(header, data):
    print("| " + " | ".join(header) + " |")
    print("|" + "---|" * len(header))
    for row in data:
        print("| " + " | ".join(map(str, row)) + " |")
    print()


def summarize(data, scale=1):
    values = sorted(data)

    def pct(p):
        return values[math.ceil(p * len(values)) - 1]

    return [
        round(x / scale, 2)
        for x in (
            statistics.median(values),
            pct(0.75) - pct(0.25),
            pct(0.95),
            pct(0.99),
            max(values),
        )
    ]


def group(data, key):
    groups = defaultdict(list)
    for item in data:
        groups[key(item)].append(item)
    return groups


fixed = group(json.loads((root / "fixed.json").read_text()), lambda r: r["workload"])


def minima():
    for name, samples in fixed.items():
        valid = [r for r in samples if r["parity"]]
        r = min(valid, key=lambda s: s["buffer_kib"])
        size = r["buffer_kib"]
        tested = {s["buffer_kib"] for s in samples}
        assert set(range(32, size + 1)) <= tested and {32, 64, 128, 256, 512} <= tested
        assert all(s["status"] != "Ok" or s["parity"] for s in samples)
        yield [
            name,
            size,
            r["verify_scratch_bytes"],
            r["nbc_bytes"],
            r["host_output_capacity_bytes"],
        ]


table(["Carga", "KiB", "Verificador (B)", "Imagen (B)", "Salida reservada (B)"], minima())

stats = ["Mediana", "IQR", "p95", "p99", "Máximo"]
startup = group(rows("startup.jsonl"), lambda r: r["case"])
assert len(startup) == 14 and all(len(v) == 100 for v in startup.values())
table(
    ["Arranque (µs)", *stats],
    ([k, *summarize([r["wall_ns"] for r in v], 1000)] for k, v in startup.items()),
)
times = defaultdict(dict)
for profile in ("core", "full"):
    for row in json.loads((root / (profile + ".json")).read_text())["results"]:
        assert len(row["raw_ms"]) == row["runs"]
        times[row["workload"]][row["mode"]] = round(statistics.median(row["raw_ms"]), 2)
table(["T1 (ms)", *next(iter(times.values()))], ([k, *v.values()] for k, v in times.items()))
if (root / "aot/samples.jsonl").exists():
    table(
        ["Carga", "Emisor", "Construcción (ms)", "Enlace (ms)", "Bytes", "Nativas", "Umbral"],
        (
            [
                r["workload"],
                r["backend"],
                round(r["build_ns"] / 1e6, 1),
                round(r["link_ns"] / 1e6, 1),
                r["binary_bytes"],
                r["native"],
                r["break_even"] or "sin cruce",
            ]
            for r in rows("aot/samples.jsonl")
        ),
    )
if (root / "persistent/samples.jsonl").exists():
    series = group(
        rows("persistent/samples.jsonl"),
        lambda r: (r["program"], r["profile"] if r["engine"] == "negu" else r["engine"]),
    )
    table(
        ["Programa", "Motor", "Primera (µs)", "p95 lote (µs)", "Trabajo/s", "Tras GC (B)"],
        (
            [
                *k,
                *[
                    round(statistics.median(r[f] for r in v) / scale, 1)
                    for f, scale in [
                        ("first_response_ns", 1000),
                        ("batch_p95_ns", 1000),
                        ("throughput_ops_s", 1),
                        ("live_after_gc_bytes", 1),
                    ]
                ],
            ]
            for k, v in series.items()
        ),
    )


def abi_rows():
    for session in (1, 2):
        for r in json.loads((root / f"am-s{session}.summary.json").read_text()):
            assert r["n_valid"] == 30 and not r["n_invalid"]
            yield [
                session,
                r["name"],
                round(r["base"]["median"], 2),
                round(r["cand"]["median"], 2),
                round(r["ratio"], 4),
                "–".join(f"{x:.4f}" for x in r["ci_bonf"]),
            ]


if (root / "am-s2.summary.json").exists():
    table(["Serie", "Sonda", "Base (ns)", "Candidato (ns)", "Cociente", "IC 99,5 %"], abi_rows())
