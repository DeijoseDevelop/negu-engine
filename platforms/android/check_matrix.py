"""Contrasta la evidencia de emulator.sh all con los APK actuales."""
from hashlib import sha256
from pathlib import Path
import re
import sys

out = Path(__file__).resolve().parents[2] / "target/portable/android"
labels = {"16384": (35, 16384), "4096": (35, 4096), "api36-4096": (36, 4096)}


def require(condition, file):
    if not condition:
        raise SystemExit(f"Evidencia ausente o incompatible en {file}")


for label in sys.argv[1:] or labels:
    api, page = labels[label]
    record = out / f"all-device-{label}.txt"
    device = record.read_text().splitlines()
    require(len(device) == 8 and device[1:4] == ["x86_64", str(page), "1"], record)
    release = {35: "15", 36: "16"}[api]
    require(f":{release}/" in device[0], record)
    for index, variant in enumerate(("runtime", "compiler")):
        folder = out / variant
        consumer = folder / "consumer"
        debug = folder / "gradle/outputs/apk/androidTest/debug/negu-debug-androidTest.apk"
        for offset, apk in enumerate((debug, consumer / "app.apk")):
            expected = device[4 + index * 2 + offset].split()[0]
            require(sha256(apk.read_bytes()).hexdigest() == expected, apk)
        tests = folder / f"instrumentation-{label}.txt"
        passed = re.search(r"^OK \((\d+) tests\)$", tests.read_text(), re.MULTILINE)
        require(passed and int(passed[1]) >= 12, tests)
        crash = folder / f"crash-{label}.txt"
        require(not re.search("JNI DETECTED ERROR|Fatal signal|Process: dev[.]negu[.]test", crash.read_text()), crash)
        initial = consumer / f"result-{label}.txt"
        result = f"OK {variant} 100/100 42"
        require(result in initial.read_text().splitlines(), initial)
        cycle = consumer / f"lifecycle-{label}.txt"
        lines = cycle.read_text().splitlines()
        require("COLLECTED" in lines and lines.count("CLOSED") >= 4, cycle)
        require("READY landscape previous=42" in lines, cycle)
        require(lines.count("READY portrait previous=42") >= 3, cycle)
        change = next((i for i, line in enumerate(lines) if line.startswith("PID ")), None)
        require(change is not None, cycle)
        pids = lines[change].split()
        require(len(pids) == 4 and pids[1] != pids[3] and result in lines[change + 1:], cycle)
        print(f"API {api}, {page} B, {variant}: {passed[1]} pruebas y ciclo de vida correctos")
