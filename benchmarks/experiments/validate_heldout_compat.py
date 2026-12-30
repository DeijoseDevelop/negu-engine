#!/usr/bin/env python3
"""Validador de compatibilidad de las 4 aplicaciones selladas AG5.

REGLA ESTRICTA DE SECRETO (AG5): este script verifica UNICAMENTE el código de
salida (0) y la coincidencia exacta del oráculo stdout. Prohibido medir,
registrar o imprimir tiempos, RSS, heap o métricas de rendimiento.
"""
import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HELDOUT = ROOT / "benchmarks" / "heldout"
MANIFEST = HELDOUT / "manifest.json"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    h.update(path.read_bytes())
    return h.hexdigest()


def run_check(argv: list[str]) -> tuple[int, str, str]:
    proc = subprocess.run(argv, capture_output=True, text=True, timeout=60)
    return proc.returncode, proc.stdout.strip(), proc.stderr.strip()


def compile_and_run_targets(app: Path, workdir: Path) -> dict[str, tuple[int, str, str]]:
    stem = app.stem
    results: dict[str, tuple[int, str, str]] = {}
    negu = ROOT / "target/release/negu"
    negu_full = ROOT / "target/lab-full/release/negu"
    nano = ROOT / "target/release/examples/nano"
    mqjs = ROOT / "benchmarks/vendor/mquickjs/src/mqjs"
    qjs = ROOT / "benchmarks/vendor/quickjs-ng/build/qjs"
    qjsc = ROOT / "benchmarks/vendor/quickjs-ng/build/qjsc"
    qjs_bcrun = ROOT / "benchmarks/vendor/quickjs-ng/build/qjs-bcrun"
    hermes = ROOT / "benchmarks/vendor/hermes/build/bin/hermes"
    hermesc = ROOT / "benchmarks/vendor/hermes/build/bin/hermesc"
    boa = ROOT / "benchmarks/vendor/boa/src/target/release/boa"
    xst = ROOT / "benchmarks/vendor/xs/src/build/bin/lin/release/xst"
    xsc = ROOT / "benchmarks/vendor/xs/src/build/bin/lin/release/xsc"
    xs_bcrun = ROOT / "benchmarks/vendor/xs/src/build/bin/lin/release/xs-bcrun"
    jsc_run = ROOT / "benchmarks/vendor/tools/jsc-run"
    node_preload = ROOT / "benchmarks/loaders/v8-node-preload.cjs"

    if negu.exists():
        nbc = workdir / f"{stem}.nbc"
        rc, _, err = run_check([str(negu), "build", str(app), "--target", "bytecode", "-o", str(nbc)])
        if rc == 0 and nbc.exists():
            results["negu-core-t0-bc"] = run_check([str(negu), "run", str(nbc), "--tier", "t0"])
            results["negu-core-t1-bc"] = run_check([str(negu), "run", str(nbc), "--tier", "t1"])
            if nano.exists():
                results["negu-nano-t0-bc"] = run_check([str(nano), str(nbc)])
            if negu_full.exists():
                results["negu-full-t1-bc"] = run_check([str(negu_full), "run", str(nbc), "--tier", "t1"])
        else:
            results["negu-build-nbc"] = (rc, "", err)

    if mqjs.exists():
        mbc = workdir / f"{stem}.mqjs.bc"
        rc, _, err = run_check([str(mqjs), "-o", str(mbc), str(app)])
        if rc == 0 and mbc.exists():
            results["mquickjs-bc"] = run_check([str(mqjs), "--memory-limit", "64M", "-b", str(mbc)])
        else:
            results["mquickjs-compile"] = (rc, "", err)

    if qjs.exists():
        results["quickjs-ng-src"] = run_check([str(qjs), str(app)])
    if qjsc.exists() and qjs_bcrun.exists():
        qbc = workdir / f"{stem}.qjs.bc"
        rc, _, err = run_check([str(qjsc), "-b", "-s", "-o", str(qbc), str(app)])
        if rc == 0 and qbc.exists():
            results["quickjs-ng-bc"] = run_check([str(qjs_bcrun), str(qbc)])
        else:
            results["quickjs-ng-compile"] = (rc, "", err)

    if hermes.exists() and hermesc.exists():
        hbc = workdir / f"{stem}.hbc"
        rc, _, err = run_check([str(hermesc), "-emit-binary", "-O", "-out", str(hbc), str(app)])
        if rc == 0 and hbc.exists():
            results["hermes-bc"] = run_check([str(hermes), str(hbc)])
        else:
            results["hermes-compile"] = (rc, "", err)

    if boa.exists():
        results["boa-src"] = run_check([str(boa), "--test262-object", str(app)])

    if xst.exists():
        results["xs-src"] = run_check([str(xst), "-s", str(app)])
    if xsc.exists() and xs_bcrun.exists():
        rc, _, err = run_check([str(xsc), "-p", "-e", "-o", str(workdir), str(app)])
        xsb = workdir / f"{stem}.xsb"
        if rc == 0 and xsb.exists():
            results["xs-bc"] = run_check([str(xs_bcrun), str(xsb)])
        else:
            results["xs-compile"] = (rc, "", err)

    jerry = ROOT / "benchmarks/vendor/jerryscript/build/bin/jerry"
    jerry_snap = ROOT / "benchmarks/vendor/jerryscript/build/bin/jerry-snapshot"
    if jerry.exists() and jerry_snap.exists():
        snap = workdir / f"{stem}.snap"
        rc, _, err = run_check([str(jerry_snap), "generate", "-o", str(snap), str(app)])
        if rc == 0 and snap.exists():
            results["jerryscript-snap"] = run_check([str(jerry), "--exec-snapshot", str(snap)])
        else:
            results["jerryscript-compile"] = (rc, "", err)

    if jsc_run.exists():
        results["jsc-jit"] = run_check([str(jsc_run), str(app)])
        results["jsc-jitless"] = run_check([str(jsc_run), "--jitless", str(app)])

    if node_preload.exists():
        results["v8-node-jit"] = run_check(["node", "--require", str(node_preload), str(app)])
        results["v8-node-jitless"] = run_check(["node", "--jitless", "--require", str(node_preload), str(app)])

    return results


def main() -> int:
    write_manifest = "--update-manifest" in sys.argv
    apps = sorted(HELDOUT.glob("heldout-*.js"))
    if len(apps) != 4:
        print(f"ERROR: se esperaban 4 aplicaciones selladas, encontradas {len(apps)}", file=sys.stderr)
        return 1

    existing = {}
    if MANIFEST.exists():
        existing = {e["file"]: e for e in json.loads(MANIFEST.read_text())["applications"]}

    failures = 0
    manifest_entries = []
    with tempfile.TemporaryDirectory(prefix="negu-heldout-compat-") as tmp:
        workdir = Path(tmp)
        for app in apps:
            digest = sha256_file(app)
            res = compile_and_run_targets(app, workdir)
            ref = res.get("negu-core-t0-bc")
            oracle = ref[1] if ref and ref[0] == 0 else None
            if not write_manifest and app.name in existing:
                exp = existing[app.name]["expected_oracle"]
                if existing[app.name]["sha256"] != digest:
                    print(f"FAIL {app.name}: SHA-256 cambió", file=sys.stderr)
                    failures += 1
                oracle = exp
            ok_targets = []
            bad_targets = []
            for target, (rc, out, err) in sorted(res.items()):
                if rc == 0 and oracle is not None and out == oracle:
                    ok_targets.append(target)
                else:
                    bad_targets.append(f"{target}(rc={rc},out={out!r},err={err[:80]!r})")
                    failures += 1
            print(f"{app.name}: sha256={digest[:12]} oracle={oracle!r} ok={len(ok_targets)}/{len(res)} targets={','.join(ok_targets)}")
            if bad_targets:
                print(f"  MISMATCH: {'; '.join(bad_targets)}", file=sys.stderr)
            prev = existing.get(app.name, {})
            manifest_entries.append({
                "file": app.name,
                "version": prev.get("version", "1.0.0"),
                "domain": prev.get("domain", ""),
                "sha256": digest,
                "expected_oracle": oracle,
                "work_units": prev.get("work_units", 0),
                "warmup_batches": prev.get("warmup_batches", 1),
                "batches": prev.get("batches", 1),
                "compatible_targets": ok_targets,
                "profiles": ["nano", "core", "full"],
            })

    if write_manifest:
        doc = {
            "suite": "ag5-heldout",
            "status": "sealed_for_aq",
            "sealed_before_optimization": True,
            "policy": "Solo se verifica código de salida 0 y coincidencia de oráculo. Prohibido difundir tiempos, RSS o heap antes de AQ.",
            "applications": manifest_entries,
        }
        MANIFEST.write_text(json.dumps(doc, indent=2) + "\n")
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
