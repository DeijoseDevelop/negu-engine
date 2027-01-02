"""Verifica la procedencia del código nativo y los assets del consumidor."""
import os
import subprocess
import sys
from tempfile import TemporaryDirectory
from hashlib import sha256
from pathlib import Path
from zipfile import ZipFile

root = Path(__file__).resolve().parents[2]
out = root / "target/portable/android"
if os.environ.get("NEGU_CONSUMER_REVISION") == "2":
    out = out / "revision2"
fixtures = root / "target/portable/fixtures"
tools = Path(os.environ["ANDROID_HOME"]) / "ndk/28.2.13676358/toolchains/llvm/prebuilt/linux-x86_64/bin"
abis = {"arm64-v8a": "AArch64", "x86_64": "X86-64"}


def inspect(name, data):
    with TemporaryDirectory() as tmp:
        lib = Path(tmp) / "library.so"
        lib.write_bytes(data)
        report = Path(tmp) / "elf.txt"
        info = subprocess.check_output([tools / "llvm-readelf", "-hlWd", lib], text=True)
        report.write_text(info)
        subprocess.run([sys.executable, Path(__file__).with_name("check_alignment.py"), report],
                       check=True)
        abi = name.split("/")[-2]
        if abis[abi] not in info:
            raise SystemExit(f"{name}: arquitectura incorrecta")
        if name.endswith("libnegu_consumer.so") and "[libnegu.so]" not in info:
            raise SystemExit(f"{name}: sin dependencia de libnegu.so")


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
            extra = [f"{prefix}lib/{abi}/libnegu_{suffix}.so" for abi in abis
                     for suffix in ("peer", "consumer")]
            if sorted(libs) != sorted([*expected, *extra]):
                raise SystemExit(f"{path}: bibliotecas inesperadas o duplicadas")
            for lib in libs:
                inspect(lib, archive.read(lib))
            for name in ("control.nbc", "number.nbc", "interop.nbc"):
                expected[f"{prefix}assets/{name}"] = (fixtures / name).read_bytes()
            for name, data in expected.items():
                if archive.read(name) != data:
                    raise SystemExit(f"{path}: cambió {name}")
        print(variant, artifact, sha256(path.read_bytes()).hexdigest())
