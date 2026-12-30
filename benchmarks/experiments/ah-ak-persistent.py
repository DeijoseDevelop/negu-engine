"""Control determinista del pico y oráculo de AG4 con ambas distribuciones."""

import hashlib
import json
import random
from pathlib import Path
import subprocess
import sys


def main(base, candidate, output, seed=None):
    samples = []
    rng = random.Random(seed)
    root = Path("benchmarks/workloads/persistent")
    manifest = json.loads((root / "manifest.json").read_text())
    with output.open("x") as stream:
        for program in manifest["programs"]:
            if program["role"] != "dev":
                continue
            path = root / program["file"]
            if hashlib.sha256(path.read_bytes()).hexdigest() != program["sha256"]:
                raise ValueError(f"Entrada modificada en {path}")
            for profile in program["profiles"]:
                binary = "persistent_bench-full" if profile == "full" else "persistent_bench"
                args = [
                    "--program", path, "--profile", profile,
                    "--tier", "t0" if profile == "nano" else "t1",
                    "--warmup", str(program["warmup_batches"]),
                    "--batches", str(program["batches"]),
                    "--work-units", str(program["work_units_per_batch"]),
                ]
                orders = [False, True] * 15 if seed else []
                rng.shuffle(orders)
                rows = []
                for i, reverse in enumerate([False, *orders]):
                    pair = [None, None]
                    for arm in ([1, 0] if reverse else [0, 1]):
                        folder = (base, candidate)[arm]
                        row = json.loads(subprocess.check_output([folder / binary, *args]))
                        print(json.dumps([str(folder), profile, path.stem, row]), file=stream, flush=True)
                        if not row["ok"] or row["oracle"] != program["expected_oracle"]:
                            raise ValueError(f"Salida incorrecta en {folder}/{profile}/{path}")
                        pair[arm] = row
                    if i:
                        rows.append(pair)
                for metric in ("create_ns", "install_ns", "first_response_ns",
                               "batch_median_ns", "peak_bytes", "throughput_ops_s"):
                    samples.append(dict(name=f"{profile}-{path.stem}", metric=metric,
                                        direction="higher" if metric == "throughput_ops_s" else "lower",
                                        orders=orders, pairs=[[a[metric], b[metric]] for a, b in rows]))
    if seed:
        raw = output.with_suffix(".pairs.json")
        raw.write_text(json.dumps(samples))
        subprocess.run([base / "negu-lab", "analyze-pairs", "--input", raw,
                        "--seed", hex(seed), "--out", output.with_suffix(".summary.json")], check=True)


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:4]), int(sys.argv[4], 0) if len(sys.argv) > 4 else None)
