"""Genera la tabla de las dos sesiones sin agregar perfiles ni ocultar errores."""

import json
from pathlib import Path
import sys


def load_session(folder):
    rows = json.loads((folder / "paired_summary.json").read_text())
    if len(rows) != 10:
        raise ValueError(f"Familia incompleta en {folder}")
    for name, row in rows.items():
        expected = 100 if name == "startup" else 30
        if (row["n_requested"] != expected or row["n_valid"] != expected
                or row["n_invalid"] or row["has_output_error"] or row["rss_masked_pairs"]
                or row["bootstrap_used"] < 10000 or row["bonferroni_pct"] < 99.5):
            raise ValueError(f"Serie inválida en {folder}/{name}")
    return rows


def cell(row, metric):
    low, high = row[metric + "_ci_bonf"]
    return f'{row[metric + "_ratio"]:.3f} [{low:.3f}, {high:.3f}]'


def report(paths):
    if len(paths) != 6:
        raise ValueError("Se requieren tres perfiles por dos sesiones")
    print("| Perfil | Carga | Tiempo S1 | Tiempo S2 | RSS S1 | RSS S2 |")
    print("|---|---|---|---|---|---|")
    for profile in ("nano", "core", "full"):
        sessions = []
        for session in ("s1", "s2"):
            folder, = [p for p in paths if p.name.endswith(f"ah-ak-{session}-{profile}")]
            sessions.append(load_session(folder))
        first, second = sessions
        if first.keys() != second.keys():
            raise ValueError("Cargas distintas entre sesiones")
        for name in first:
            if first[name]["stdout"] != second[name]["stdout"]:
                raise ValueError(f"Salidas distintas en {profile}/{name}")
            cells = [cell(data[name], metric) for metric in ("wall", "rss") for data in sessions]
            print("|", " | ".join([profile, name, *cells]), "|")


if __name__ == "__main__":
    report(list(map(Path, sys.argv[1:])))
