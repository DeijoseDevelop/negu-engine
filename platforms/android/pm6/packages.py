"""Coste por ABI del contenido firmado y de una transferencia gzip local."""
import csv
import gzip
import hashlib
import json
from pathlib import Path
from zipfile import ZipFile

out = Path(__file__).resolve().parents[3] / "target/portable/android"
base = out / "splits"
rows = json.loads((base / "report.json").read_text())
sizes = {}
for row in rows:
    key = row["variant"], row["abi"], row["api"]
    folder = base / key[0] / key[1] / str(key[2])
    raw = compressed = engine = clients = assets = 0
    for name, expected in row["files"].items():
        path = folder / name
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(path)
        raw += len(data)
        compressed += len(gzip.compress(data, compresslevel=9, mtime=0))
        with ZipFile(path) as archive:
            for entry in archive.infolist():
                if entry.filename.endswith("/libnegu.so"):
                    engine += entry.file_size
                elif entry.filename.endswith(".so"):
                    clients += entry.file_size
                elif entry.filename.endswith(".nbc"):
                    assets += entry.file_size
    if key in sizes or raw != row["bytes"]:
        raise ValueError(key)
    sizes[key] = raw, compressed, engine, clients, assets

with (out / "pm6-packages.csv").open("w") as stream:
    writer = csv.writer(stream)
    writer.writerow(["variant", "abi", "api", "apk", "gzip", "engine", "other_so", "nbc", "apk_delta", "gzip_delta"])
    for (variant, abi, api), values in sorted(sizes.items()):
        control = sizes["empty", abi, api]
        writer.writerow([variant, abi, api, *values, values[0]-control[0], values[1]-control[1]])
