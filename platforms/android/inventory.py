"""Inventario de bytes del APK universal. No estima el uso de disco ni de RAM."""
import csv
from hashlib import sha256
from pathlib import Path
from zipfile import ZipFile

out = Path(__file__).resolve().parents[2] / "target/portable/android"
rows = []
for variant in ("runtime", "compiler"):
    package = out / variant
    aar = package / "gradle/outputs/aar/negu-release.aar"
    apk = package / "consumer/app.apk"
    with ZipFile(apk) as archive:
        for abi in ("arm64-v8a", "x86_64"):
            for lib in ("negu", "negu_jni", "negu_consumer", "negu_peer"):
                entry = archive.getinfo(f"lib/{abi}/lib{lib}.so")
                rows.append([variant, abi, lib, entry.file_size, entry.compress_size,
                             sha256(archive.read(entry)).hexdigest()])
    print(variant, "AAR", aar.stat().st_size, "APK", apk.stat().st_size)
with (out / "native-files.csv").open("w", newline="") as stream:
    writer = csv.writer(stream)
    writer.writerow(["variant", "abi", "library", "bytes", "zip_bytes", "sha256"])
    writer.writerows(rows)
