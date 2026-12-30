"""Contrasta AK3 con las mismas fuentes, modos y número de iteraciones."""
import json
from pathlib import Path
import random
import subprocess
import sys


def main(root):
    for source in sorted(Path("benchmarks/workloads").glob("*.js")):
        images = []
        for name in ("base", "ak3"):
            path = root / name
            image = path / source.with_suffix(".nbc").name
            subprocess.run([path / "negu", "build", source, "--target", "bytecode",
                            "-o", image], check=True)
            images.append(image.read_bytes())
        if images[0] != images[1]:
            raise ValueError(f"Imágenes distintas para {source}")

    for session, seed in [("s1", 0x414B0301), ("s2", 0x414B0302)]:
        orders = [False, True] * 15
        random.Random(seed).shuffle(orders)
        samples = {}
        for i, reverse in enumerate([False, *orders]):
            paths = ["base", "ak3"]
            if reverse:
                paths.reverse()
            pair = {}
            for name in paths:
                rows = json.loads(subprocess.check_output([root / name / "compile_profile"]))
                pair[name] = {(r["case"], r["mode"]): r for r in rows}
            if i == 0:
                continue
            for key, base in pair["base"].items():
                cand = pair["ak3"][key]
                if any(base[k] != cand[k] for k in base if not k.endswith("_ns")):
                    raise ValueError(key)
                for field in ("total_ns", "codegen_ns"):
                    samples.setdefault(("-".join(key), field), []).append([base[field], cand[field]])
        raw = root / f"compiler-{session}.json"
        raw.write_text(json.dumps([dict(name=name, metric=field, pairs=data, orders=orders)
                                   for (name, field), data in samples.items()]))
        subprocess.run(["benchmarks/results/ah-ak/base/negu-lab", "analyze-pairs", "--input", raw,
                        "--seed", hex(seed), "--out", raw.with_suffix(".summary.json")], check=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
