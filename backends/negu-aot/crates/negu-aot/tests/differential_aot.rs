use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use negu_aot::{AotBackend, BuildOptions, OptLevel, build_native};

fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("negu_aot_diff_{}_{nanos}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    p
}

fn negu_cli_bin() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../target/release/negu")
}

fn rt_lib_path() -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    for prof in ["release", "debug"] {
        let p = base.join(prof).join("libnegu_aot_rt.a");
        if p.is_file() {
            return p;
        }
    }
    panic!("falta libnegu_aot_rt.a; compila negu-aot-rt primero");
}

fn run_bin(bin: &Path, args: &[&str]) -> (bool, String, String) {
    let out = Command::new(bin).args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn differential_t0_vs_cranelift_and_llvm_all_workloads() {
    let dir = temp_dir();
    let cli = negu_cli_bin();
    assert!(
        cli.is_file(),
        "compila `cargo build --release -p negu-cli` antes de ejecutar pruebas diferenciales"
    );
    let rt = rt_lib_path();
    let workloads = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../benchmarks/workloads");

    for name in [
        "startup.js",
        "fibonacci.js",
        "arithmetic-loop.js",
        "string-build.js",
        "array-ops.js",
        "object-shapes.js",
        "closures.js",
        "app-bundle.js",
    ] {
        let js = workloads.join(name);
        let (t0_ok, t0_out, t0_err) = run_bin(&cli, &["run", js.to_str().unwrap(), "--tier", "t0"]);
        assert!(t0_ok, "T0 falló en {name}: {t0_err}");

        for (tag, backend) in [("cl", AotBackend::Cranelift), ("ll", AotBackend::Llvm)] {
            let out_bin = dir.join(format!("{name}_{tag}"));
            build_native(&BuildOptions {
                input: js.clone(),
                output: out_bin.clone(),
                backend,
                opt: OptLevel::O2,
                emit_ir: None,
                emit_obj: None,
                rt_lib: Some(rt.clone()),
                gc_sections: false,
            })
            .unwrap_or_else(|e| panic!("{tag} falló compilando {name}: {e}"));

            let (ok, stdout, stderr) = run_bin(&out_bin, &[]);
            assert!(ok, "{tag} falló ejecutando {name}: {stderr}");
            assert_eq!(
                stdout, t0_out,
                "divergencia {tag} vs T0 en {name}: got={stdout:?} expected={t0_out:?}"
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn differential_corpus_73_t0_t1_cranelift_llvm() {
    let dir = temp_dir();
    let cli = negu_cli_bin();
    assert!(
        cli.is_file(),
        "compila `cargo build --release -p negu-cli` antes de ejecutar pruebas diferenciales"
    );
    let rt = rt_lib_path();
    let corpus =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../tests/differential/corpus.js");
    assert!(corpus.is_file(), "no existe {}", corpus.display());

    let (t0_ok, t0_out, t0_err) = run_bin(&cli, &["run", corpus.to_str().unwrap(), "--tier", "t0"]);
    assert!(t0_ok, "T0 falló en corpus.js: {t0_err}");
    let (t1_ok, t1_out, t1_err) = run_bin(&cli, &["run", corpus.to_str().unwrap(), "--tier", "t1"]);
    assert!(t1_ok, "T1 falló en corpus.js: {t1_err}");
    assert_eq!(t1_out, t0_out, "divergencia T1 vs T0 en corpus.js");
    assert_eq!(
        t0_out.lines().count(),
        73,
        "corpus.js debe producir 73 líneas, produjo {}",
        t0_out.lines().count()
    );

    for (tag, backend) in [("cl", AotBackend::Cranelift), ("ll", AotBackend::Llvm)] {
        let out_bin = dir.join(format!("corpus_{tag}"));
        let report = build_native(&BuildOptions {
            input: corpus.clone(),
            output: out_bin.clone(),
            backend,
            opt: OptLevel::O2,
            emit_ir: None,
            emit_obj: None,
            rt_lib: Some(rt.clone()),
            gc_sections: true,
        })
        .unwrap_or_else(|e| panic!("{tag} falló compilando corpus.js: {e}"));
        assert_eq!(report.native_fns + report.fallback_fns, report.total_fns);
        assert_eq!(report.functions.len(), report.total_fns);
        let json = report.to_json(backend, OptLevel::O2, true);
        assert!(json.contains("\"functions\": ["));
        assert!(json.contains("\"gc_sections\": true"));

        let (ok, stdout, stderr) = run_bin(&out_bin, &[]);
        assert!(ok, "{tag} falló ejecutando corpus.js: {stderr}");
        assert_eq!(stdout, t0_out, "divergencia {tag} vs T0 en corpus.js");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn differential_k1_semantics_and_invalidations() {
    let dir = temp_dir();
    let cli = negu_cli_bin();
    assert!(cli.is_file(), "falta target/release/negu");
    let rt = rt_lib_path();

    let src = r#"
print(0 in [10]);
print(2 in [10]);
try { print(1 in 5); } catch (e) { print("in-err:" + e.name); }
const hi = { [Symbol.hasInstance](x) { return x === 7; } };
print(7 instanceof hi, 8 instanceof hi);
try { print(({}) instanceof 42); } catch (e) { print("inst-err:" + e.name); }
function strictThis() { "use strict"; return this === undefined; }
function sloppyThis() { return this === globalThis; }
print(strictThis(), sloppyThis());
for (var k = 0; k < 90; k++) { globalThis["dg" + k] = k; }
var dgAcc = 0;
for (var i = 0; i < 10; i++) { dgAcc += dg85; }
print(dgAcc);
Object.defineProperty(globalThis, "dg85", { get() { return 3; }, configurable: true });
print(dg85, typeof dg85);
Object.defineProperty(globalThis, "dgRo", { value: 4, writable: false, configurable: true });
dgRo = 99;
print(dgRo);
let eqHits = 0;
const box = { valueOf() { eqHits++; return 5; } };
print(box == 5, eqHits);
try { (42).x = 1; print("sloppy-prim:ok"); } catch (e) { print("sloppy-prim:" + e.name); }
try { (function() { "use strict"; (42).x = 1; })(); } catch (e) { print("strict-prim:" + e.name); }
const fr = Object.freeze([1, 2]);
fr[0] = 9;
print(fr[0]);
const holeArr = [, 2];
Array.prototype[0] = 99;
print(holeArr[0]);
delete Array.prototype[0];
try { print(+Symbol("s")); } catch (e) { print("sym-pos:" + e.name); }
"#;
    let js = dir.join("k1_sem.js");
    fs::write(&js, src).unwrap();

    let (t0_ok, t0_out, t0_err) = run_bin(&cli, &["run", js.to_str().unwrap(), "--tier", "t0"]);
    assert!(t0_ok, "T0 falló en k1_sem.js: {t0_err}");
    let (t1_ok, t1_out, t1_err) = run_bin(&cli, &["run", js.to_str().unwrap(), "--tier", "t1"]);
    assert!(t1_ok, "T1 falló en k1_sem.js: {t1_err}");
    assert_eq!(t1_out, t0_out, "T1 vs T0 en k1_sem.js");

    for (tag, backend) in [("cl", AotBackend::Cranelift), ("ll", AotBackend::Llvm)] {
        let out_bin = dir.join(format!("k1_sem_{tag}"));
        build_native(&BuildOptions {
            input: js.clone(),
            output: out_bin.clone(),
            backend,
            opt: OptLevel::O2,
            emit_ir: None,
            emit_obj: None,
            rt_lib: Some(rt.clone()),
            gc_sections: false,
        })
        .unwrap_or_else(|e| panic!("{tag} falló compilando k1_sem.js: {e}"));
        let (ok, stdout, stderr) = run_bin(&out_bin, &[]);
        assert!(ok, "{tag} falló ejecutando k1_sem.js: {stderr}");
        assert_eq!(stdout, t0_out, "divergencia {tag} vs T0 en k1_sem.js");
    }

    // Presupuesto en recursión nativa pura (sin bucle) debe cortar la ejecución.
    let fib_js = dir.join("fib_budget.js");
    fs::write(
        &fib_js,
        "function fib(n){ return n < 2 ? n : fib(n-1) + fib(n-2); } fib(25);",
    )
    .unwrap();
    for (tag, backend) in [("cl", AotBackend::Cranelift), ("ll", AotBackend::Llvm)] {
        let out_bin = dir.join(format!("fib_budget_{tag}"));
        build_native(&BuildOptions {
            input: fib_js.clone(),
            output: out_bin.clone(),
            backend,
            opt: OptLevel::O2,
            emit_ir: None,
            emit_obj: None,
            rt_lib: Some(rt.clone()),
            gc_sections: false,
        })
        .unwrap();
        let (ok, _, _) = run_bin(&out_bin, &["--budget", "500"]);
        assert!(
            !ok,
            "{tag} debió agotar presupuesto en fib(25) con --budget 500"
        );
    }

    // Reporte JSON debe distinguir motivos `generator`, `async` y `unsupported_op`.
    let fb_js = dir.join("fb_report.js");
    fs::write(
        &fb_js,
        "function* g(){ yield 1; } async function a(){ return await 1; } function f(){ try { 1; } finally { 2; } } 1;",
    )
    .unwrap();
    let fb_bin = dir.join("fb_report_ll");
    let report = build_native(&BuildOptions {
        input: fb_js,
        output: fb_bin,
        backend: AotBackend::Llvm,
        opt: OptLevel::O2,
        emit_ir: None,
        emit_obj: None,
        rt_lib: Some(rt),
        gc_sections: false,
    })
    .unwrap();
    assert!(
        report.fallback_fns >= 3,
        "se esperaban >= 3 fallbacks, got {}",
        report.fallback_fns
    );
    let json = report.to_json(AotBackend::Llvm, OptLevel::O2, false);
    assert!(
        json.contains("\"generator\""),
        "falta motivo generator: {json}"
    );
    assert!(json.contains("\"async\""), "falta motivo async: {json}");
    assert!(
        json.contains("unsupported_op"),
        "falta motivo unsupported_op: {json}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn differential_edge_cases_and_interpreter_fallback() {
    let dir = temp_dir();
    let cli = negu_cli_bin();
    let rt = rt_lib_path();

    let cases: [(&str, &str, bool); 7] = [
        (
            "num_edges",
            r#"
            print(Object.is(-0, 0 * -1));
            print(Object.is(-0, -4 % 2));
            print(Object.is(-0, 0 / -1));
            print(Object.is(-0, -0));
            print(2147483647 + 1);
            print(-2147483648 - 1);
            print(-(-2147483648));
            print(Number.isNaN(0 / 0));
            print(1 / 0);
            print((-1) >>> 0);
            "#,
            true,
        ),
        (
            "try_catch_and_proxy",
            r#"
            let hits = 0;
            const p = new Proxy({ a: 10 }, {
                get(t, k) { hits++; return t[k] * 2; }
            });
            print(p.a + ":" + hits);
            try {
                let x = null;
                x.foo;
            } catch (e) {
                print(e.name);
            }
            try {
                throw "boom";
            } catch (e) {
                print(e);
            }
            "#,
            true,
        ),
        (
            "closures_and_sort",
            r#"
            function mk(v) { return { inc(d) { v += d; return v; } }; }
            const c = mk(10);
            print(c.inc(5) + ":" + c.inc(2));
            const a = [5, 1, 9, 3, 2];
            a.sort((x, y) => y - x);
            print(a.join(","));
            "#,
            true,
        ),
        (
            "fallback_gen_async_eval",
            r#"
            function* gen() { yield 10; yield 20; return 30; }
            const g = gen();
            print(g.next().value + ":" + g.next().value + ":" + g.next().value);
            let out = 0;
            async function af() { const v = await Promise.resolve(42); out = v; }
            af();
            print(eval("20 + 22"));
            try { 1; } finally { print("fin"); }
            "#,
            true,
        ),
        (
            "stack_overflow",
            "function rec(n) { return rec(n + 1); } rec(0);",
            false,
        ),
        (
            "budget_uncatchable",
            "try { while (true) {} } catch (e) { print('bad'); }",
            false,
        ),
        (
            "global_ic_invalidation",
            r#"
            var g = 1;
            var hits = 0;
            for (var i = 0; i < 10; i++) {
                g = g + i;
            }
            print(g);
            Object.defineProperty(globalThis, "g", {
                get() { return 77; },
                set(v) { hits += v; },
                configurable: true
            });
            print(g);
            g = 5;
            g = 3;
            print(hits);
            Object.defineProperty(globalThis, "ro", {
                value: 9,
                writable: false,
                configurable: true
            });
            for (var j = 0; j < 4; j++) {
                ro = 99;
            }
            print(ro);
            print(+("42"));
            print(~5);
            print(!"hi");
            print("" + (+0));
            print(Object.is(-0, +(-0)));
            "#,
            true,
        ),
    ];

    for (name, src, expect_ok) in cases {
        let js = dir.join(format!("{name}.js"));
        fs::write(&js, src).unwrap();
        let extra: &[&str] = match name {
            "stack_overflow" => &["--stack-limit", "32"],
            "budget_uncatchable" => &["--budget", "2000"],
            _ => &[],
        };
        let mut t0_args = vec!["run", js.to_str().unwrap(), "--tier", "t0"];
        t0_args.extend_from_slice(extra);
        let (t0_ok, t0_out, _) = run_bin(&cli, &t0_args);
        assert_eq!(t0_ok, expect_ok, "T0 inesperado en {name}");

        for (tag, backend) in [("cl", AotBackend::Cranelift), ("ll", AotBackend::Llvm)] {
            let out_bin = dir.join(format!("{name}_{tag}"));
            build_native(&BuildOptions {
                input: js.clone(),
                output: out_bin.clone(),
                backend,
                opt: OptLevel::O2,
                emit_ir: None,
                emit_obj: None,
                rt_lib: Some(rt.clone()),
                gc_sections: false,
            })
            .unwrap_or_else(|e| panic!("{tag} falló compilando {name}: {e}"));

            let (ok, stdout, stderr) = run_bin(&out_bin, extra);
            assert_eq!(
                ok, expect_ok,
                "{tag} exit inesperado en {name}: ok={ok} stderr={stderr}"
            );
            if expect_ok {
                assert_eq!(stdout, t0_out, "divergencia {tag} vs T0 en {name}");
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
