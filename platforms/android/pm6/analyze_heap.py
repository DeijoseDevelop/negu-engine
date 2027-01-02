"""Atribuye cada muestra al primer marco nativo de Negu desde el asignador."""
import csv
import io
import os
from pathlib import Path
import subprocess
import sys
from collections import Counter

folder = Path(sys.argv[1])
processor = os.environ.get("TRACE_PROCESSOR", "trace_processor_shell")
symbolizer = Path(os.environ["ANDROID_HOME"]) / "ndk/28.2.13676358/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-addr2line"


def query(trace, *args):
    output = subprocess.check_output([processor, *args, trace], text=True)
    return list(csv.DictReader(io.StringIO(output)))


for variant in ("runtime", "compiler"):
    trace = folder / f"{variant}.trace"
    issues = query(trace, "-Q", """SELECT name, value FROM stats WHERE value > 0
        AND (severity IN ('data_loss','error') OR name IN
        ('heapprofd_buffer_overran','heapprofd_client_error','heapprofd_buffer_corrupted'))""")
    if issues:
        raise ValueError(f"Traza incompleta {trace}: {issues}")
    records = query(trace, "-q", Path(__file__).with_name("heap.sql"))
    processes = sorted({int(r["upid"]) for r in records})
    if len(processes) != 2:
        raise ValueError(f"Se esperaban dos procesos en {trace}")
    symbols = {}
    for lib in ("libnegu.so", "libnegu_jni.so"):
        offsets = sorted({r["rel_pc"] for r in records if r["library"] == lib})
        if not offsets:
            continue
        binary = folder.parent / variant / "jni/arm64-v8a" / lib
        lines = subprocess.check_output([symbolizer, "-Cf", "-e", binary],
                                        input="".join(hex(int(n))+"\n" for n in offsets), text=True).splitlines()
        if len(lines) != 2 * len(offsets):
            raise ValueError(binary)
        for n, line in zip(offsets, lines[::2]):
            symbols[lib, n] = line
    with (folder / f"{variant}-frames.csv").open("w") as stream:
        writer = csv.writer(stream)
        writer.writerow(["upid", "ts", "library", "pc", "symbol", "allocated", "delta"])
        for pid in processes:
            samples = [r for r in records if int(r["upid"]) == pid]
            stamps = sorted({r["ts"] for r in samples})
            if len(stamps) < 2:
                raise ValueError(f"Faltan cortes de memoria para {pid}")
            totals, live = Counter(), Counter()
            for row in samples:
                lib, pc = row["library"], row["rel_pc"]
                name = symbols[lib, pc]
                writer.writerow([pid, row["ts"], lib, pc, name, row["allocated"], row["delta"]])
                totals[name] += int(row["allocated"])
                live[name] += int(row["delta"])
            print(variant, pid, len(stamps), "asignados", sum(totals.values()), "saldo", sum(live.values()))
            print(totals.most_common(4), [(n, b) for n, b in live.items() if b][:8])
