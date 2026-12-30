"""Alternar dos libnegu.so compiladas con la misma receta de am-boundary."""

import csv
import json
import os
import random
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

out = Path("benchmarks/results/al-ao")
libs = [Path(p).resolve(strict=True) for p in sys.argv[1:]]
if len(libs) != 2 or libs[0].read_bytes() == libs[1].read_bytes():
    raise ValueError("Se requieren las bibliotecas base y candidata distintas")
temp = tempfile.TemporaryDirectory(dir=out)
for arm, path in enumerate(libs):
    directory = Path(temp.name) / str(arm)
    directory.mkdir()
    (directory / "libnegu.so").symlink_to(path)
for session, seed in enumerate((0x414D0301, 0x414D0302), 1):
    orders = [False, True] * 15
    random.Random(seed).shuffle(orders)
    pairs = {}
    for i, reverse in enumerate([False, *orders], -1):
        for arm in [1, 0] if reverse else [0, 1]:
            env = dict(os.environ, LD_LIBRARY_PATH=str(Path(temp.name) / str(arm)))
            raw = subprocess.check_output([out / "boundary"], env=env, text=True)
            (out / f"am-s{session}-{i}-{arm}.csv").write_text(raw)
            if i < 0:
                continue
            rows = list(csv.DictReader(raw.splitlines()))
            for k in dict.fromkeys(r["case"] for r in rows):
                values = [int(r["ns"]) / int(r["count"]) for r in rows if r["case"] == k]
                pairs.setdefault(k, [[None, None] for _ in orders])[i][arm] = statistics.median(
                    values
                )
    path = out / f"am-s{session}.json"
    path.write_text(
        json.dumps(
            [dict(name=k, direction="lower", orders=orders, pairs=v) for k, v in pairs.items()]
        )
    )
    subprocess.run(
        [
            "benchmarks/results/ag-baseline/bins/negu-lab",
            "analyze-pairs",
            "--input",
            path,
            "--seed",
            hex(seed),
            "--bonferroni-m",
            str(max(10, len(pairs))),
            "--out",
            path.with_suffix(".summary.json"),
        ],
        check=True,
    )
