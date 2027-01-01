"""Contrasta la evidencia de emulator.sh all y lite con los APK actuales."""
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
    lite = re.fullmatch(r"lite-(1024|1536|1792|2048)-api(24|35|36)-(4096|16384)", label)
    if lite:
        ram, api, page = map(int, lite.groups())
        memory = out / f"memory-{label}.txt"
        kib = int(memory.read_text().splitlines()[0].split()[1])
        require((ram - 256) * 1024 < kib <= ram * 1024, memory)
    else:
        require(label in labels, label)
        api, page = labels[label]
    prefix = "pm2" if lite else "all"
    record = out / f"{prefix}-device-{label}.txt"
    device = record.read_text().splitlines()
    require(len(device) == 8 and device[1:4] == ["x86_64", str(page), "1"], record)
    release = {24: "7.0", 35: "15", 36: "16"}[api]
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
        require(passed and int(passed[1]) >= (17 if lite else 12), tests)
        crash = folder / f"crash-{label}.txt"
        require(not re.search("JNI DETECTED ERROR|Fatal signal|Process: dev[.]negu[.]test", crash.read_text()), crash)
        initial = consumer / f"result-{label}.txt"
        result = f"OK {variant} 100/100 42"
        require(result in initial.read_text().splitlines(), initial)
        if lite:
            parts = sorted((out / "splits" / variant / "x86_64" / str(api)).glob("*.apk"))
            expected = sorted(sha256(part.read_bytes()).hexdigest() for part in parts)
            split = consumer / f"splits-{label}.txt"
            lines = split.read_text().splitlines()
            installed = Path(f"{split}.installed").read_text().splitlines()
            require(len(parts) == 2 and installed == expected, split)
            require(sorted(line.split()[0] for line in lines[1:3]) == expected, split)
            require(lines[0].split()[0] == sha256((consumer / "app.aab").read_bytes()).hexdigest(), split)
            require([line.split("=")[-1] for line in lines if line.startswith("READY ")] == ["42", "0"], split)
            require(lines.count(result) == 2, split)
            if api == 24:
                print(f"API 24, {page} B, {variant}: {passed[1]} pruebas y APK divididos correctos")
                continue
            for victim in (1, 2):
                window = consumer / f"windows-{label}-{victim}.txt"
                events = window.read_text().splitlines()
                require(any(re.fullmatch(r"VISIBLE [0-9]+ [0-9]+", s) for s in events), window)
                require(f"SURVIVED {3-victim} CLOSED {victim}" in events, window)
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
