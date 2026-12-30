"""Sonda AG4 con Hermes JSI y QuickJS-ng. Ejecutar bajo limit-load.sh."""

import hashlib
import json
import os
import subprocess
from pathlib import Path

root = Path("benchmarks/workloads/persistent")
out = Path("benchmarks/results/al-ao/persistent")
out.mkdir(parents=True, exist_ok=True)
h = Path(os.environ.get("HERMES_ROOT", "../elur/elur-universal/hermes"))
rev = subprocess.check_output(["git", "-C", h, "rev-parse", "HEAD"], text=True).strip()
if rev != "2d3084618ed93f82db11d22562c094a76ca9f007":
    raise ValueError(rev)
host = out / "hermes-host"
subprocess.run(
    [
        "c++",
        "-std=c++17",
        "-O3",
        "-DNDEBUG",
        f"-I{h}/API",
        f"-I{h}/API/jsi",
        f"-I{h}/public",
        f"-I{h}/include",
        "benchmarks/loaders/hermes-persistent.cpp",
        "-Wl,--start-group",
        *sorted((h / "build").rglob("*.a")),
        "-Wl,--end-group",
        "-l:libicuuc.so.74",
        "-l:libicui18n.so.74",
        "-l:libicudata.so.74",
        "-pthread",
        "-ldl",
        "-o",
        host,
    ],
    check=True,
)
hermesc = "benchmarks/vendor/hermes/build/bin/hermesc"


def compile_image(name, source):
    js = out / (name + ".js")
    image = js.with_suffix(".hbc")
    js.write_text(source)
    subprocess.run([hermesc, "-O", "-emit-binary", "-out", image, js], check=True)
    return image


def drivers(n):
    setup = compile_image("setup", "var __pb_acc=0; if(typeof setup==='function') setup();")
    read = compile_image(
        "read",
        "if(typeof readBatchResult==='function') __pb_acc=(__pb_acc+readBatchResult())|0; __pb_acc & 0x7fffffff;",
    )
    verify = compile_image(
        "verify",
        f"var xFinal=__pb_acc & 0x7fffffff; (typeof verifyFinal==='function'?verifyFinal(xFinal,{n}):1)+':'+xFinal;",
    )
    return [setup, read, verify] + [
        compile_image(
            f"batch{i}",
            f"var __pb_r=runBatch({i}); if(typeof readBatchResult!=='function') __pb_acc=(__pb_acc+__pb_r)|0;",
        )
        for i in range(n)
    ]


bins = {}
for profile in ("core", "full"):
    subprocess.run(
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "-p",
            "negu-engine",
            "--features",
            profile + ",nano",
            "--example",
            "persistent_bench",
        ],
        check=True,
    )
    bins[profile] = out / profile
    subprocess.run(["cp", "target/release/examples/persistent_bench", bins[profile]], check=True)
cache = {}
with (out / "samples.jsonl").open("w") as stream:
    for p in json.loads((root / "manifest.json").read_text())["programs"]:
        path = root / p["file"]
        if p["role"] != "dev" and path.stem != "ctrl-reactivity-batch":
            continue
        if hashlib.sha256(path.read_bytes()).hexdigest() != p["sha256"]:
            raise ValueError(path)
        warm, count, units = map(
            str, (p["warmup_batches"], p["batches"], p["work_units_per_batch"])
        )
        n = int(warm) + int(count)
        if n not in cache:
            cache[n] = drivers(n)
        args = ["--program", path, "--warmup", warm, "--batches", count, "--work-units", units]
        commands = [
            [host, warm, units, compile_image(path.stem, path.read_text()), *cache[n]],
            [bins["full"], "--profile", "full", "--tier", "t1", *args],
            ["benchmarks/vendor/tools/qjs-persistent-bench", *args],
            [bins["core"], "--profile", "core", "--tier", "t1", *args],
        ]
        for i in range(6):
            for cmd in commands[:: (-1 if i % 2 else 1)]:
                row = json.loads(subprocess.check_output(cmd))
                if row["oracle"] != p["expected_oracle"]:
                    raise ValueError((path, row))
                row.update(program=path.stem, sample=i)
                print(json.dumps(row), file=stream, flush=True)
