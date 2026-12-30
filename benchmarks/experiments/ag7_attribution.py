#!/usr/bin/env python3
"""Micro-suite controlada de atribución AG7 sobre los 5 ejes requeridos."""
import argparse
import json
import pathlib
import statistics
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]

MICRO_SUITE = {
    # Eje 1: globales vs locales vs capturadas (2M iteraciones)
    "e1_global_loop": ("var acc = 0; for (var i = 0; i < 2000000; i++) { acc = (acc + (i * 3 + 7) % 5) | 0; } print(acc);", 2_000_000),
    "e1_local_loop": ("function f() { var acc = 0; for (var i = 0; i < 2000000; i++) { acc = (acc + (i * 3 + 7) % 5) | 0; } return acc; } print(f());", 2_000_000),
    "e1_captured_loop": ("function m() { var acc = 0; return function() { for (var i = 0; i < 2000000; i++) { acc = (acc + (i * 3 + 7) % 5) | 0; } return acc; }; } print(m()());", 2_000_000),
    # Eje 2: llamadas directas vs capturada inmutable vs closure mutable vs indirecta array (500k llamadas)
    "e2_direct_nocap": ("function f(x) { return (x + 3) | 0; } function main() { var s = 0; for (var i = 0; i < 500000; i++) s = (s + f(i)) | 0; return s; } print(main());", 500_000),
    "e2_direct_readonly_cap": ("function main() { var k = 3; function f(x) { return (x + k) | 0; } var s = 0; for (var i = 0; i < 500000; i++) s = (s + f(i)) | 0; return s; } print(main());", 500_000),
    "e2_closure_mutable": ("function mk() { var c = 0; return function(x) { c = (c + x) | 0; return c; }; } function main() { var g = mk(); var s = 0; for (var i = 0; i < 500000; i++) s = (s + g(1)) | 0; return s; } print(main());", 500_000),
    "e2_indirect_array": ("function mk(k) { var c = k; return function(x) { c = (c + 1) | 0; return (c + x) | 0; }; } function main() { var a = []; for (var j = 0; j < 16; j++) a.push(mk(j)); var s = 0; for (var i = 0; i < 500000; i++) s = (s + a[i & 15](1)) | 0; return s; } print(main());", 500_000),
    # Eje 3: métodos propios vs prototipo (1 y 2 saltos) (500k llamadas)
    "e3_own_prop": ("function main() { var o = { x: 7 }; var s = 0; for (var i = 0; i < 500000; i++) s = (s + o.x) | 0; return s; } print(main());", 500_000),
    "e3_proto_1hop": ("function A(x) { this.x = x; } A.prototype.get = function() { return this.x; }; function main() { var o = new A(7); var s = 0; for (var i = 0; i < 500000; i++) s = (s + o.get()) | 0; return s; } print(main());", 500_000),
    "e3_proto_2hop": ("function A(x) { this.x = x; } A.prototype.get = function() { return this.x; }; function B(x) { A.call(this, x); } B.prototype = Object.create(A.prototype); function main() { var o = new B(7); var s = 0; for (var i = 0; i < 500000; i++) s = (s + o.get()) | 0; return s; } print(main());", 500_000),
    # Eje 4: formas estables vs polimórficas (4) vs megamórficas (12) vs creación con transición
    "e4_mono_get": ("function main() { var o = { a: 1, b: 2 }; var s = 0; for (var i = 0; i < 400000; i++) s = (s + o.a) | 0; return s; } print(main());", 400_000),
    "e4_poly4_get": ("function main() { var arr = [{a:1,b:2},{b:2,a:1},{c:3,a:1},{d:4,a:1}]; var s = 0; for (var i = 0; i < 400000; i++) s = (s + arr[i & 3].a) | 0; return s; } print(main());", 400_000),
    "e4_mega12_get": ("function main() { var arr = []; for (var k = 0; k < 12; k++) { var o = {}; o['p'+k] = k; o.a = k + 1; arr.push(o); } var s = 0; for (var i = 0; i < 400000; i++) s = (s + arr[i % 12].a) | 0; return s; } print(main());", 400_000),
    "e4_create_transition": ("function main() { var s = 0; for (var i = 0; i < 100000; i++) { var o = {}; o.x = i; o.y = i + 1; o.z = i + 2; s = (s + o.z) | 0; } return s; } print(main());", 100_000),
    # Eje 5: lectura vs materialización de cadenas (50k ops)
    "e5_rope_concat_only": ("function main() { var s = ''; for (var i = 0; i < 50000; i++) s += 'ab'; return s.length; } print(main());", 50_000),
    "e5_rope_flatten_charcode": ("function main() { var s = ''; for (var i = 0; i < 50000; i++) s += 'ab'; var h = 0; for (var j = 0; j < s.length; j += 100) h = (h + s.charCodeAt(j)) | 0; return h; } print(main());", 50_000),
    "e5_slice_compare": ("function main() { var base = ''; for (var i = 0; i < 2000; i++) base += 'abcd'; var h = 0; for (var j = 0; j < 20000; j++) { var p = base.slice((j & 63) * 4, (j & 63) * 4 + 8); if (p === 'abcdabcd') h++; } return h; } print(main());", 20_000),
}


def resolve_bin(bins_dir: pathlib.Path, name: str, fallbacks: list[str]) -> str:
    cand = bins_dir / name
    if cand.exists():
        return str(cand)
    for rel in fallbacks:
        p = ROOT / rel
        if p.exists():
            return str(p)
    raise FileNotFoundError(f"no se encontró binario {name} ni en {bins_dir} ni en {fallbacks}")


def measure_kv(rss_run: str, kv: pathlib.Path, argv: list[str], runs: int = 7) -> tuple[float, int, str]:
    subprocess.check_call([rss_run, str(kv), *argv], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    walls, rsses = [], []
    out = ""
    for _ in range(runs):
        p = subprocess.run([rss_run, str(kv), *argv], capture_output=True, text=True)
        if p.returncode != 0:
            raise RuntimeError(f"failed {argv}: {p.stderr}")
        out = p.stdout.strip()
        d = dict(l.split("=", 1) for l in kv.read_text().splitlines() if "=" in l)
        walls.append(int(d["wall_ns"]))
        rsses.append(int(d["maxrss_kib"]))
    return statistics.median(walls), int(statistics.median(rsses)), out


def main():
    parser = argparse.ArgumentParser(description="Micro-suite controlada de atribución AG7 (5 ejes).")
    parser.add_argument("--bins-dir", type=pathlib.Path, default=ROOT / "benchmarks/results/ag-baseline/bins")
    parser.add_argument("--out-dir", type=pathlib.Path, default=ROOT / "benchmarks/results/ag-baseline/ag7")
    parser.add_argument("--runs", type=int, default=7)
    args = parser.parse_args()

    out_dir = args.out_dir
    out_dir.mkdir(parents=True, exist_ok=True)
    rss_run = str(ROOT / "benchmarks/vendor/tools/rss-run")
    negu = resolve_bin(args.bins_dir, "negu", ["target/release/negu"])
    negu_full = resolve_bin(args.bins_dir, "negu-full", ["target/lab-full/release/negu"])
    nano = resolve_bin(args.bins_dir, "nano", ["target/release/examples/nano"])
    mqjs = str(ROOT / "benchmarks/vendor/mquickjs/src/mqjs")
    qjsc = str(ROOT / "benchmarks/vendor/quickjs-ng/build/qjsc")
    qjs_bcrun = str(ROOT / "benchmarks/vendor/quickjs-ng/build/qjs-bcrun")
    hermes = str(ROOT / "benchmarks/vendor/hermes/build/bin/hermes")
    hermesc = str(ROOT / "benchmarks/vendor/hermes/build/bin/hermesc")

    rows = []
    with tempfile.TemporaryDirectory(prefix="negu-ag7-") as td:
        tdir = pathlib.Path(td)
        kv = tdir / "stat.kv"
        empty_js = tdir / "empty.js"
        empty_js.write_text("print(0);\n")
        e_nbc, e_mbc, e_qbc, e_hbc = tdir / "e.nbc", tdir / "e.mq", tdir / "e.qjs", tdir / "e.hbc"
        subprocess.check_call([negu, "build", str(empty_js), "--target", "bytecode", "-o", str(e_nbc)])
        subprocess.check_call([mqjs, "-o", str(e_mbc), str(empty_js)])
        subprocess.check_call([qjsc, "-b", "-s", "-o", str(e_qbc), str(empty_js)])
        subprocess.check_call([hermesc, "-emit-binary", "-O", "-out", str(e_hbc), str(empty_js)])

        def engine_cmds(nbc, mbc, qbc, hbc):
            return [
                ("nano", [nano, str(nbc)]),
                ("core_t0", [negu, "run", str(nbc), "--tier", "t0"]),
                ("core", [negu, "run", str(nbc), "--tier", "t1"]),
                ("full", [negu_full, "run", str(nbc), "--tier", "t1"]),
                ("mquickjs", [mqjs, "--memory-limit", "64M", "-b", str(mbc)]),
                ("quickjs-ng", [qjs_bcrun, str(qbc)]),
                ("hermes", [hermes, str(hbc)]),
            ]

        startup_ns = {}
        for ename, argv in engine_cmds(e_nbc, e_mbc, e_qbc, e_hbc):
            med_ns, med_rss, _ = measure_kv(rss_run, kv, argv, runs=15)
            startup_ns[ename] = med_ns
            print(f"STARTUP {ename}: {med_ns/1e6:.3f} ms ({med_rss} KiB)", flush=True)

        for mname, (code, ops) in MICRO_SUITE.items():
            js = tdir / f"{mname}.js"
            js.write_text(code + "\n")
            nbc, mbc, qbc, hbc = tdir / f"{mname}.nbc", tdir / f"{mname}.mq", tdir / f"{mname}.qjs", tdir / f"{mname}.hbc"
            subprocess.check_call([negu, "build", str(js), "--target", "bytecode", "-o", str(nbc)])
            subprocess.check_call([mqjs, "-o", str(mbc), str(js)])
            subprocess.check_call([qjsc, "-b", "-s", "-o", str(qbc), str(js)])
            subprocess.check_call([hermesc, "-emit-binary", "-O", "-out", str(hbc), str(js)])
            entry = {"micro": mname, "ops": ops, "engines": {}}
            ref_out = None
            for ename, argv in engine_cmds(nbc, mbc, qbc, hbc):
                med_ns, med_rss, out = measure_kv(rss_run, kv, argv, runs=args.runs)
                if ref_out is None:
                    ref_out = out
                elif out != ref_out:
                    sys.exit(f"AG7 MISMATCH {mname}/{ename}: {out!r} != {ref_out!r}")
                marginal_ns = max(0.0, med_ns - startup_ns[ename])
                entry["engines"][ename] = {
                    "wall_ns_median": med_ns,
                    "marginal_ns": marginal_ns,
                    "ns_per_op": marginal_ns / ops,
                    "rss_kib": med_rss,
                }
            entry["oracle"] = ref_out
            rows.append(entry)
            print(
                f"{mname}: nano={entry['engines']['nano']['ns_per_op']:.1f} "
                f"t0={entry['engines']['core_t0']['ns_per_op']:.1f} "
                f"core={entry['engines']['core']['ns_per_op']:.1f} "
                f"full={entry['engines']['full']['ns_per_op']:.1f} "
                f"mqjs={entry['engines']['mquickjs']['ns_per_op']:.1f} "
                f"qjs={entry['engines']['quickjs-ng']['ns_per_op']:.1f} "
                f"hermes={entry['engines']['hermes']['ns_per_op']:.1f} ns/op",
                flush=True,
            )

    out_path = out_dir / "attribution.json"
    out_path.write_text(json.dumps({"startup_ns": startup_ns, "rows": rows}, indent=2) + "\n")
    print(f"AG7 ATTRIBUTION WRITTEN: {out_path}", flush=True)


if __name__ == "__main__":
    main()
