"""Inspecciona el producto de Gradle después del strip de símbolos."""
from io import BytesIO
from pathlib import Path
import json
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile

aar, tools = map(Path, sys.argv[1:])
abis = {"arm64-v8a": "AArch64", "x86_64": "X86-64"}
exports = set(re.findall(r"^NEGU_API .*?\b(negu_\w+)\(", Path(
    "crates/negu-ffi/include/negu.h").read_text(), re.MULTILINE))
expected = sorted(f"jni/{abi}/{name}.so" for abi in abis for name in ("libnegu", "libnegu_jni"))

with ZipFile(aar) as archive, TemporaryDirectory() as tmp:
    if sorted(n for n in archive.namelist() if n.endswith(".so")) != expected:
        sys.exit("Bibliotecas faltantes, adicionales o duplicadas")
    metadata = json.loads(archive.read("prefab/prefab.json"))
    if metadata["name"] != "negu" or metadata["schema_version"] != 2:
        sys.exit("Metadatos Prefab incorrectos")
    for header in (Path("crates/negu-ffi/include/negu.h"), Path("sdk/cpp/include/negu.hpp")):
        if archive.read("prefab/modules/negu/include/" + header.name) != header.read_bytes():
            sys.exit(f"Cabecera incorrecta: {header}")
    archive.getinfo("prefab/modules/negu/include/negu-link.cmake")
    with ZipFile(BytesIO(archive.read("classes.jar"))) as classes:
        for name in ("Negu", "NeguSession", "SessionApi", "NeguException", "Binding",
                     "WireValue", "TypedBinding", "NeguValue", "NeguObject", "NeguArray",
                     "NeguFunction", "NeguArrayBuffer", "NeguHostObject", "NeguSymbol",
                     "NeguBigInt", "NeguTypedCallback", "NeguHostProperty", "NeguReference"):
            classes.getinfo(f"dev/negu/{name}.class")
    if b"dev.negu.Negu" not in archive.read("proguard.txt"):
        sys.exit("Falta la regla de consumidor JNI")
    for entry in expected:
        _, abi, name = entry.split("/")
        lib = Path(tmp) / name
        lib.write_bytes(archive.read(entry))
        info = subprocess.check_output([tools / "llvm-readelf", "-W", "-h", "-l", "-d", lib], text=True)
        if not re.search(r"Machine:.*" + abis[abi], info):
            sys.exit(f"Arquitectura incorrecta en {entry}")
        report = Path(tmp) / "segments.txt"
        report.write_text(info)
        subprocess.run([sys.executable, Path(__file__).with_name("check_alignment.py"), report], check=True)
        symbols = subprocess.check_output([tools / "llvm-nm", "-D", "--defined-only", lib], text=True)
        names = {row.split()[-1] for row in symbols.splitlines() if row.strip()}
        if name == "libnegu.so":
            if not exports or {n for n in names if n.startswith("negu_")} != exports:
                sys.exit(f"ABI distinta de negu.h en {entry}")
        elif not ({"Java_dev_negu_Negu_check", "Java_dev_negu_Negu_runNumber"} <= names
                  and re.search(r"NEEDED.*\[libnegu\.so\]", info)):
            sys.exit(f"Puente JNI incompleto en {entry}")
        if name == "libnegu_jni.so":
            required = {"open", "bind", "invoke", "read", "jobs", "collect", "signal", "drop",
                        "liveHandles", "invokeValue", "getGlobalValue", "setGlobalValue",
                        "objectNew", "objectGet", "objectSet", "objectHas", "objectDelete",
                        "objectKeys", "objectGetPrototype", "objectSetPrototype", "arrayNew",
                        "arrayLength", "arrayGet", "arraySet", "arrayPush", "callFunction",
                        "callMethod", "construct", "arrayBufferSize", "arrayBufferRead",
                        "arrayBufferWrite", "releaseHandle", "bindTyped", "retain", "hostNew", "bufferNew", "referenceSlots"}
            if not {"Java_dev_negu_SessionApi_" + method for method in required} <= names:
                sys.exit(f"Sesiones JNI incompletas en {entry}")
        print(entry, "OK")
