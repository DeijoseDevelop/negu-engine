"""Verifica la procedencia del código nativo y los assets del consumidor."""
from hashlib import sha256
from pathlib import Path
from zipfile import ZipFile

root = Path(__file__).resolve().parents[2]
out = root / "target/portable/android"
fixtures = root / "target/portable/fixtures"
for variant in ("runtime", "compiler"):
    package = out / variant
    consumer = package / "consumer"
    aar = package / "gradle/outputs/aar/negu-release.aar"
    with ZipFile(aar) as library:
        native = {name.removeprefix("jni/"): library.read(name)
                  for name in library.namelist() if name.startswith("jni/") and name.endswith(".so")}
    if len(native) != 4:
        raise SystemExit(f"{aar}: se esperaban cuatro bibliotecas")
    if not (consumer / "mapping.txt").stat().st_size:
        raise SystemExit(f"{variant}: falta el mapa de R8")
    for artifact, prefix in (("app.aab", "base/"), ("app.apk", "")):
        path = consumer / artifact
        with ZipFile(path) as archive:
            expected = {f"{prefix}lib/{name}": data for name, data in native.items()}
            libs = [n for n in archive.namelist() if n.endswith(".so")]
            if sorted(libs) != sorted(expected):
                raise SystemExit(f"{path}: bibliotecas inesperadas o duplicadas")
            for name in ("control.nbc", "number.nbc"):
                expected[f"{prefix}assets/{name}"] = (fixtures / name).read_bytes()
            for name, data in expected.items():
                if archive.read(name) != data:
                    raise SystemExit(f"{path}: cambió {name}")
        print(variant, artifact, sha256(path.read_bytes()).hexdigest())
