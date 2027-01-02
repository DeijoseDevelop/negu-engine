"""Genera y valida conjuntos instalables con el Bundletool de AGP."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import sys
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "target/portable/android"
if os.environ.get("NEGU_CONSUMER_REVISION") == "2":
    OUT = OUT / "revision2"
SDK = Path(os.environ["ANDROID_HOME"])
TOOLS = SDK / "build-tools/36.0.0"


def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def bundle(*args):
    subprocess.run(["java", "-XX:ActiveProcessorCount=1", "-Xmx512m", "-cp",
                    os.environ["BUNDLETOOL_CP"], "com.android.tools.build.bundletool.BundleToolMain",
                    *args], check=True)


def empty_bundle(work):
    # Control mínimo sin DEX, bibliotecas ni recursos del consumidor.
    manifest = work / "AndroidManifest.xml"
    manifest.write_text("""<manifest xmlns:android="http://schemas.android.com/apk/res/android"
        package="dev.negu.empty" android:versionCode="1" android:versionName="1.0">
        <uses-sdk android:minSdkVersion="24" android:targetSdkVersion="36"/>
        <application android:hasCode="false" />
    </manifest>""")
    subprocess.run([TOOLS / "aapt2", "link", "--proto-format", "-I",
                    SDK / "platforms/android-36/android.jar", "--manifest", manifest,
                    "-o", work / "empty.apk"], check=True)
    with ZipFile(work / "empty.apk") as source, ZipFile(work / "base.zip", "w") as module:
        for name in source.namelist():
            path = "manifest/" + name if name == manifest.name else name
            module.writestr(path, source.read(name))
    bundle("build-bundle", f"--modules={work}/base.zip", f"--output={work}/empty.aab")
    return work / "empty.aab"


def payload(apks, abi):
    result = {}
    for apk in apks:
        with ZipFile(apk) as archive:
            for name in archive.namelist():
                if name.startswith((f"lib/{abi}/", "assets/")):
                    if name in result:
                        raise ValueError(f"{apk}: entrada duplicada {name}")
                    result[name] = hashlib.sha256(archive.read(name)).hexdigest()
                elif name.startswith("lib/") and len(apks) > 1:
                    raise ValueError(f"{apk}: ABI ajena {name}")
    return result


def generate(work):
    rows = []
    verified = {}
    baseline = {}
    for variant in ("empty", "runtime", "compiler"):
        folder = OUT / variant / "consumer"
        aab = empty_bundle(work) if variant == "empty" else folder / "app.aab"
        archive = work / f"{variant}.apks"
        bundle("build-apks", "--max-threads=1", f"--aapt2={TOOLS}/aapt2",
               f"--bundle={aab}", f"--output={archive}")
        for abi in ("x86_64", "arm64-v8a"):
            for api in (24, 35, 36):
                spec = work / "device.json"
                spec.write_text(json.dumps(dict(supportedAbis=[abi], supportedLocales=["es-CO"],
                                                screenDensity=420, sdkVersion=api)))
                dest = work / variant / abi / str(api)
                bundle("extract-apks", f"--apks={archive}", f"--device-spec={spec}",
                       f"--output-dir={dest}")
                apks = sorted(dest.glob("*.apk"))
                if len(apks) != (1 if variant == "empty" else 2):
                    raise ValueError(f"Conjunto inesperado en {dest}")
                files = {p.name: digest(p) for p in apks}
                for apk in apks:
                    key = files[apk.name]
                    if key not in verified:
                        subprocess.run([TOOLS / "zipalign", "-c", "-P", "16", "4", apk], check=True)
                        info = subprocess.check_output([TOOLS / "apksigner", "verify",
                                                        "--print-certs", apk], text=True)
                        verified[key] = [s for s in info.splitlines() if "certificate SHA-256 digest:" in s]
                    if not verified[key] or verified[key] != next(iter(verified.values())):
                        raise ValueError(f"Firmante inesperado en {apk}")
                size = sum(p.stat().st_size for p in apks)
                if variant == "empty":
                    baseline[abi, api] = size
                else:
                    expected = payload([folder / "app.apk"], abi)
                    if f"lib/{abi}/libnegu.so" not in expected or payload(apks, abi) != expected:
                        raise ValueError(f"Contenido incompatible en {dest}")
                rows.append(dict(variant=variant, abi=abi, api=api, aab=digest(aab),
                                 files=files, bytes=size, delta=size - baseline[abi, api]))
    for row in rows:
        relative = Path(row["variant"]) / row["abi"] / str(row["api"])
        dest = OUT / "splits" / relative
        dest.mkdir(parents=True, exist_ok=True)
        for stale in dest.glob("*.apk"):
            if stale.name not in row["files"]:
                stale.unlink()
        for name in row["files"]:
            (dest / name).write_bytes((work / relative / name).read_bytes())
    (OUT / "splits/report.json").write_text(json.dumps(rows, indent=2) + "\n")


def verify(out):
    base = out / "splits"
    rows = json.loads((base / "report.json").read_text())
    expected = {(v, abi, api) for v in ("empty", "runtime", "compiler")
                for abi in ("x86_64", "arm64-v8a") for api in (24, 35, 36)}
    for row in rows:
        v, abi, api = row["variant"], row["abi"], row["api"]
        expected.remove((v, abi, api))
        folder = base / v / abi / str(api)
        files = sorted(folder.glob("*.apk"))
        if {p.name: digest(p) for p in files} != row["files"] or not files:
            raise ValueError(f"APK ausente, modificado o sobrante en {folder}")
        if sum(p.stat().st_size for p in files) != row["bytes"]:
            raise ValueError(f"Tamaño incompatible en {folder}")
        if v != "empty":
            consumer = out / v / "consumer"
            if digest(consumer / "app.aab") != row["aab"]:
                raise ValueError(f"AAB distinto al de la selección {folder}")
            if payload(files, abi) != payload([consumer / "app.apk"], abi):
                raise ValueError(f"Contenido incompatible con el universal en {folder}")
    if expected:
        raise ValueError(f"Faltan selecciones: {expected}")
    print("12 conjuntos y 6 controles verificados")


if __name__ == "__main__":
    if len(sys.argv) == 1:
        with tempfile.TemporaryDirectory() as tmp:
            generate(Path(tmp))
    elif sys.argv[1:] != ["--check"]:
        raise SystemExit("Uso: splits.py [--check]")
    verify(OUT)
