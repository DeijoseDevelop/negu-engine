#!/usr/bin/env python3
"""Ejecuta la colección fijada de bibliotecas JS separando parse, carga y ejecución."""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
MANIFEST = HERE / "manifest.json"
VENDOR = HERE / "vendor"


def build_harness(code: str, lib: dict) -> str:
    fmt = lib["format"]
    smoke = lib["smoke_js"]
    if fmt == "cjs":
        return (
            "var module = { exports: {} };\n"
            "var exports = module.exports;\n"
            f"{code}\n"
            "var lib = module.exports;\n"
            f"{smoke}\n"
        )
    # UMD/IIFE: expose globalThis alias without Node/DOM APIs
    gname = lib["global_name"]
    return (
        "var globalThisRef = (typeof globalThis !== 'undefined') ? globalThis : (function(){ return this; })();\n"
        "var self = globalThisRef;\n"
        "var window = undefined;\n"
        "var module = undefined;\n"
        "var exports = undefined;\n"
        "var define = undefined;\n"
        f"{code}\n"
        f"if (typeof {gname} === 'undefined') var {gname} = globalThisRef[{json.dumps(gname)}];\n"
        f"{smoke}\n"
    )


def build_load_only(code: str, lib: dict) -> str:
    fmt = lib["format"]
    if fmt == "cjs":
        return (
            "var module = { exports: {} };\n"
            "var exports = module.exports;\n"
            f"{code}\n"
            "print('LOADED');\n"
        )
    return (
        "var globalThisRef = (typeof globalThis !== 'undefined') ? globalThis : (function(){ return this; })();\n"
        "var self = globalThisRef;\n"
        "var window = undefined;\n"
        "var module = undefined;\n"
        "var exports = undefined;\n"
        "var define = undefined;\n"
        f"{code}\n"
        "print('LOADED');\n"
    )


def classify_failure(stderr: str) -> str:
    s = stderr.lower()
    if "math.random" in s:
        return "host_capability"
    if "syntaxerror" in s:
        return "engine_bug:syntax"
    if "require" in s or "process" in s or "window" in s or "document" in s:
        return "host_capability"
    if "memoria del heap" in s or "cola de trabajos" in s:
        return "engine_bug:resource"
    if "profundidad máxima" in s:
        return "engine_bug:depth"
    if "typeerror" in s or "referenceerror" in s:
        return "engine_bug:runtime"
    return "engine_bug:other"


def run_cmd(cmd: list[str], timeout: int) -> dict:
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        return {"rc": r.returncode, "stdout": r.stdout, "stderr": r.stderr}
    except subprocess.TimeoutExpired:
        return {"rc": -1, "stdout": "", "stderr": "TIMEOUT"}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--negu", default="./target/release/negu")
    ap.add_argument("--qjs", default="./benchmarks/vendor/quickjs-ng/build/qjs")
    ap.add_argument("--tier", default="t1", choices=["t0", "t1"])
    ap.add_argument("--fast", action="store_true")
    ap.add_argument("--no-qjs", action="store_true")
    ap.add_argument("--require-all-pass", action="store_true")
    ap.add_argument("--min-passed", type=int, default=0)
    ap.add_argument("--out", default="")
    ap.add_argument("--timeout", type=int, default=15)
    ap.add_argument("--budget", default="100000000")
    ap.add_argument("--require-all-qjs", action="store_true")
    args = ap.parse_args()

    data = json.loads(MANIFEST.read_text(encoding="utf-8"))
    results = []
    passed = 0
    total = 0

    with tempfile.TemporaryDirectory() as td:
        for lib in data["libraries"]:
            if lib.get("skip_reason"):
                continue
            if args.fast and not lib.get("fast"):
                continue
            total += 1
            name = lib["name"]
            version = lib["version"]
            entry = VENDOR / f"{name}-{version}" / lib["entry"]
            code = entry.read_text(encoding="utf-8")

            js_load = Path(td) / f"{name}.load.js"
            js_full = Path(td) / f"{name}.full.js"
            nbc_full = Path(td) / f"{name}.full.nbc"
            js_load.write_text(build_load_only(code, lib), encoding="utf-8")
            js_full.write_text(build_harness(code, lib), encoding="utf-8")

            if args.no_qjs:
                if "expected_stdout" not in lib:
                    print(f"ERROR: {name}@{version} carece de expected_stdout para --no-qjs")
                    return 1
                qjs_res = {"rc": 0, "stdout": lib["expected_stdout"], "stderr": ""}
            else:
                qjs_res = run_cmd([args.qjs, str(js_full)], args.timeout)
            rec = {
                "name": name,
                "version": version,
                "format": lib["format"],
                "qjs_ok": qjs_res["rc"] == 0,
                "qjs_stdout": qjs_res["stdout"],
                "qjs_stderr": qjs_res["stderr"].strip(),
                "compile_ok": False,
                "load_ok": False,
                "exec_ok": False,
                "match_qjs": False,
                "first_failure": "",
                "category": "",
                "stderr_head": "",
            }

            comp = run_cmd([args.negu, "build", str(js_full), "--target", "bytecode", "-o", str(nbc_full)], args.timeout)
            if comp["rc"] == 0:
                rec["compile_ok"] = True
                load_r = run_cmd([args.negu, "run", str(js_load), "--tier", args.tier, "--budget", args.budget], args.timeout)
                if load_r["rc"] == 0 and load_r["stdout"].strip() == "LOADED":
                    rec["load_ok"] = True
                    exec_r = run_cmd([args.negu, "run", str(nbc_full), "--tier", args.tier, "--budget", args.budget], args.timeout)
                    rec["negu_stdout"] = exec_r["stdout"]
                    rec["negu_rc"] = exec_r["rc"]
                    if exec_r["rc"] == 0:
                        rec["exec_ok"] = True
                        if rec["qjs_ok"] and exec_r["stdout"] == qjs_res["stdout"]:
                            rec["match_qjs"] = True
                            passed += 1
                        else:
                            rec["first_failure"] = "output_mismatch"
                            rec["category"] = "engine_bug:semantics"
                    else:
                        head = exec_r["stderr"].strip().splitlines()[0] if exec_r["stderr"].strip() else f"rc={exec_r['rc']}"
                        rec["first_failure"] = "exec"
                        rec["stderr_head"] = head
                        rec["category"] = classify_failure(exec_r["stderr"])
                else:
                    head = load_r["stderr"].strip().splitlines()[0] if load_r["stderr"].strip() else f"rc={load_r['rc']}"
                    rec["first_failure"] = "load"
                    rec["stderr_head"] = head
                    rec["category"] = classify_failure(load_r["stderr"])
            else:
                head = comp["stderr"].strip().splitlines()[0] if comp["stderr"].strip() else f"rc={comp['rc']}"
                rec["first_failure"] = "compile"
                rec["stderr_head"] = head
                rec["category"] = classify_failure(comp["stderr"])

            status = "PASS" if rec["match_qjs"] else f"FAIL({rec['first_failure']}:{rec['category']})"
            print(f"{name:18s} {version:8s} | qjs={'OK' if rec['qjs_ok'] else 'ERR':3s} | {status} | {rec['stderr_head']}")
            results.append(rec)

    summary = {
        "negu": args.negu,
        "tier": args.tier,
        "fast": args.fast,
        "passed": passed,
        "total": total,
        "qjs_passed": sum(1 for r in results if r["qjs_ok"]),
        "results": results,
    }
    print(f"\nSUMMARY: {passed}/{total} matched quickjs-ng (qjs valid: {summary['qjs_passed']}/{total})")
    if args.out:
        Path(args.out).parent.mkdir(parents=True, exist_ok=True)
        Path(args.out).write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    if args.require_all_qjs and summary["qjs_passed"] != total:
        return 1
    if args.require_all_pass and passed != total:
        return 1
    if args.min_passed and passed < args.min_passed:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
