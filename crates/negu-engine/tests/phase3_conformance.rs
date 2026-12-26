#![cfg(feature = "compiler")]

//! Suite determinista local de conformidad y equivalencia diferencial
//! fuente vs. `.nbc` (Fase 3, `ADR-0014`). Corre sin red en CI.

use std::cell::RefCell;
use std::rc::Rc;

use negu_engine::{Engine, Error, Value};

#[cfg(feature = "compiler")]
fn eval_and_nbc_match(src: &str, expected: &str) {
    let engine = Engine::builder().instruction_budget(500_000_000).build();

    let run_mode = |use_nbc: bool| -> String {
        let mut ctx = engine.create_context().unwrap();
        let out = Rc::new(RefCell::new(Vec::<String>::new()));
        let out_c = Rc::clone(&out);
        Engine::register_native(
            &mut ctx,
            "print",
            1,
            Engine::make_host_callback(move |ctx, _this, args| {
                let line = args
                    .iter()
                    .map(|&v| ctx.format_value(v))
                    .collect::<Vec<_>>()
                    .join(" ");
                out_c.borrow_mut().push(line);
                Ok(Value::UNDEFINED)
            }),
        )
        .unwrap();
        let val = if use_nbc {
            let raw = engine.compile_to_nbc(src).unwrap();
            let module = engine.load_nbc(&raw).unwrap();
            engine.run_module(&mut ctx, module).unwrap()
        } else {
            engine.eval_in(&mut ctx, src).unwrap()
        };
        let captured = out.borrow().join("\n");
        if captured.is_empty() {
            ctx.format_value(val)
        } else {
            captured
        }
    };

    assert_eq!(run_mode(false), expected, "fuente falló para: {src}");
    assert_eq!(run_mode(true), expected, ".nbc falló para: {src}");
}

#[cfg(feature = "compiler")]
#[test]
fn differential_source_vs_nbc_covers_core_ecmascript() {
    eval_and_nbc_match("1 + 2 * 3;", "7");
    eval_and_nbc_match("2 ** 10;", "1024");
    eval_and_nbc_match("null ?? 'ok';", "ok");
    eval_and_nbc_match("typeof missingVar;", "undefined");
    eval_and_nbc_match(
        "function make(step) { var v = 0; return function() { v += step; return v; }; } var c = make(3); c(); c();",
        "6",
    );
    eval_and_nbc_match("const f = (a, b = 10) => `${a}:${b}`; f(5);", "5:10");
    eval_and_nbc_match(
        "const [a, , b = 3] = [1, 2]; const { x, y: z } = { x: a, y: b }; x + z;",
        "4",
    );
    eval_and_nbc_match(
        "class Point { constructor(x, y) { this.x = x; this.y = y; } sum() { return this.x + this.y; } } new Point(4, 5).sum();",
        "9",
    );
    eval_and_nbc_match(
        "var log = ''; try { log += 't'; throw 'e'; } catch (e) { log += e; } finally { log += 'f'; } log;",
        "tef",
    );
    eval_and_nbc_match(
        "var sum = 0; for (var x of [10, 20, 30]) { sum += x; } sum;",
        "60",
    );
    eval_and_nbc_match(
        "JSON.stringify(JSON.parse('{\"a\":[3,1,2]}').a.sort(function(x,y){ return x - y; }));",
        "[1,2,3]",
    );
    eval_and_nbc_match(
        "var a = 0; a ||= 5; a &&= 9; var b = null; b ??= 4; var o = { x: 0 }; o.x ||= 7; [a, b, o.x].join(',');",
        "9,4,7",
    );
    eval_and_nbc_match(
        "var err = ''; try { const c = 1; c = 2; } catch (e) { err = e.name; } err;",
        "TypeError",
    );
    eval_and_nbc_match(
        "var log = ''; function f() { try { log += 't'; return 1; } finally { log += 'f'; } } var r = f(); log + ':' + r;",
        "tf:1",
    );
    eval_and_nbc_match(
        "function g() { try { return 1; } finally { return 2; } } g();",
        "2",
    );
    eval_and_nbc_match(
        "var log = ''; for (var i = 0; i < 3; i++) { try { if (i === 1) continue; if (i === 2) break; log += i; } finally { log += 'f'; } } log;",
        "0fff",
    );
}

#[test]
fn motor_errors_cannot_be_caught_by_js_try_catch() {
    let engine = Engine::builder().instruction_budget(200).build();
    assert_eq!(
        engine
            .eval("try { while (true) {} } catch (e) { 42; }")
            .err(),
        Some(Error::BudgetExceeded)
    );

    let oom_engine = Engine::builder()
        .instruction_budget(50_000)
        .heap_limit(16 * 1024)
        .build();
    assert_eq!(
        oom_engine
            .eval("var a = []; try { while (true) { a.push({ x: 1, y: 2 }); } } catch (e) { 42; }")
            .err(),
        Some(Error::OutOfMemory)
    );
}

#[test]
fn enforces_call_stack_limit_and_fast_benchmark_oracles() {
    let stack_engine = Engine::builder()
        .instruction_budget(100_000)
        .stack_limit(64)
        .build();
    assert!(matches!(
        stack_engine.eval("function r() { return r(); } r();").err(),
        Some(Error::UncaughtException { ref name, .. }) if name == "RangeError"
    ));

    let fast_workloads = [("startup.js", "3"), ("app-bundle.js", "426718")];
    for (file, expected) in fast_workloads {
        let path = format!("../../benchmarks/workloads/{file}");
        let src = std::fs::read_to_string(&path).unwrap();
        eval_and_nbc_match(&src, expected);
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore)]
fn matches_heavy_benchmark_oracles_in_release() {
    let workloads = [
        ("arithmetic-loop.js", "20000000"),
        ("fibonacci.js", "317811"),
        ("closures.js", "3001579"),
        ("object-shapes.js", "997796927:200000"),
        ("array-ops.js", "62499028:0:250:500000"),
        ("string-build.js", "200000:201045"),
    ];
    for (file, expected) in workloads {
        let path = format!("../../benchmarks/workloads/{file}");
        let src = std::fs::read_to_string(&path).unwrap();
        eval_and_nbc_match(&src, expected);
    }
}
