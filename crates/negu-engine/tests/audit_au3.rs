#![cfg(feature = "compiler")]

use std::process::Command;
use std::thread;

use negu_engine::{Engine, Error};

fn run_on_1mib_stack<F>(f: F)
where
    F: FnOnce() + Send + 'static,
{
    thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn au3_1_arrow_rest_and_trailing_comma() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            const r1 = ((...args) => args.length)(1, 2);
            const r2 = ((a, b = 1, ...r) => [a, b, r.join(",")].join(":"))(10, undefined, 20, 30);
            const r3 = ((a,) => a)(7);
            const r4 = ((a, b,) => a + b)(3, 4);
            const r5 = ((...[x, y]) => x * 10 + y)(2, 5);
            var asyncOk = "";
            (async (...args) => args.join("-"))(4, 5, 6).then(v => { asyncOk = v; });
            [r1, r2, r3, r4, r5].join("|");
            "#,
        )
        .unwrap();
    assert_eq!(ctx.format_value(out), "2|10:1:20,30|7|7|25");
    let _ = engine.poll_jobs(&mut ctx, 16);
    let async_out = engine.eval_in(&mut ctx, "asyncOk").unwrap();
    assert_eq!(ctx.format_value(async_out), "4-5-6");

    let invalid = [
        "(...a, b) => a",
        "(...a,) => a",
        "(...a = []) => a",
        "(...args)",
        "async (...a, b) => a",
        "async (...a,) => a",
        "async (...a = []) => a",
        "((...a) => { 'use strict'; return a; })",
        "(a, ...a) => a",
        "var x = (...a);",
    ];
    for src in invalid {
        let err = engine.eval(src);
        assert!(
            matches!(err, Err(Error::SyntaxError(_))),
            "se esperaba SyntaxError para `{src}`, se obtuvo: {err:?}"
        );
    }
}

#[test]
fn au3_6_contextual_of_and_static() {
    let engine = Engine::new(500_000);
    let sloppy = r#"
        var of = 10;
        let static = 20;
        function add(of, static) { return of + static; }
        function ofFn() { return 1; }
        function staticFn() { return 2; }
        class OfCls { m() { return 3; } }
        var ofClsVal = (function () { class of { m() { return 3; } } return new of().m(); })();
        var sum = 0;
        for (let of of [1, 2, 3]) { sum += of; }
        var sum2 = 0;
        var iterOf;
        for (iterOf of [4, 5]) { sum2 += iterOf; }
        var s = 0;
        of: { s += 1; break of; s += 100; }
        static: { s += 2; break static; s += 100; }
        var { of: dOf, static: dSt } = { of: 6, static: 7 };
        var obj = { of: 1, static: 2 };
        [of, static, add(3, 4), ofFn(), staticFn(), ofClsVal, sum, sum2, s, dOf, dSt, obj.of, obj.static].join(",");
    "#;
    let mut ctx = engine.create_context().unwrap();
    let out = engine.eval_in(&mut ctx, sloppy).unwrap();
    assert_eq!(ctx.format_value(out), "10,20,7,1,2,3,6,9,3,6,7,1,2");

    let strict_of = r#"
        "use strict";
        var of = 5;
        function f(of) { return of + 1; }
        var s = 0;
        for (const of of [2, 3]) { s += of; }
        of: { s += 1; break of; s += 50; }
        var ofClsVal = (function () { class of { m() { return 9; } } return new of().m(); })();
        [of, f(2), s, ofClsVal].join(",");
    "#;
    let out2 = engine.eval_in(&mut ctx, strict_of).unwrap();
    assert_eq!(ctx.format_value(out2), "5,3,6,9");

    let invalid = [
        "'use strict'; var static = 1;",
        "'use strict'; let static = 1;",
        "'use strict'; function f(static) { return static; }",
        "function f(static) { 'use strict'; return static; }",
        "'use strict'; static: { break static; }",
        "class static {}",
        "class C { m() { var static = 1; return static; } }",
        "class C { m(static) { return static; } }",
    ];
    for src in invalid {
        let err = engine.eval(src);
        assert!(
            matches!(err, Err(Error::SyntaxError(_))),
            "se esperaba SyntaxError para `{src}`, se obtuvo: {err:?}"
        );
    }
}

#[test]
fn au3_9_object_literal_proto_semantics() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            const p = { x: 42 };
            const o1 = { __proto__: p };
            const o2 = { "__proto__": p };
            const o3 = { __proto__: null };
            const o4 = { __proto__: 42 };
            const o5 = { __proto__: "str" };
            const o6 = { ["__proto__"]: p };
            const __proto__ = p;
            const o7 = { __proto__ };
            const o8 = { __proto__() { return 9; } };
            const o9 = { get __proto__() { return 11; } };
            const o10 = { ["__proto__"]: 1, ["__proto__"]: 2 };
            [
                Object.getPrototypeOf(o1) === p,
                o1.x,
                Object.prototype.hasOwnProperty.call(o1, "__proto__"),
                Object.getPrototypeOf(o2) === p,
                Object.getPrototypeOf(o3) === null,
                Object.getPrototypeOf(o4) === Object.prototype,
                Object.getPrototypeOf(o5) === Object.prototype,
                Object.getPrototypeOf(o6) === Object.prototype,
                o6.__proto__ === p,
                Object.prototype.hasOwnProperty.call(o6, "__proto__"),
                Object.getPrototypeOf(o7) === Object.prototype,
                o7.__proto__ === p,
                Object.getPrototypeOf(o8) === Object.prototype,
                o8.__proto__(),
                Object.getPrototypeOf(o9) === Object.prototype,
                o9.__proto__,
                o10.__proto__,
            ].join(",");
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "true,42,false,true,true,true,true,true,true,true,true,true,true,9,true,11,2"
    );

    // En asignación por desestructuración sí se permiten múltiples claves `__proto__`.
    let destr = engine
        .eval_in(
            &mut ctx,
            "var da = 0, db = 0; ({ __proto__: da, __proto__: db } = { [\"__proto__\"]: 7 }); da + ':' + db;",
        )
        .unwrap();
    assert_eq!(ctx.format_value(destr), "7:7");

    let invalid = [
        "({ __proto__: null, __proto__: {} })",
        "({ __proto__: null, \"__proto__\": {} })",
        "({ \"__proto__\": null, __proto__: {} })",
        "function f() { return { __proto__: null, __proto__: {} }; }",
    ];
    for src in invalid {
        let err = engine.eval(src);
        assert!(
            matches!(err, Err(Error::SyntaxError(_))),
            "se esperaba SyntaxError para `{src}`, se obtuvo: {err:?}"
        );
    }
}

#[test]
fn au3_12_nested_functions_and_long_then_chains_on_1mib_stack() {
    run_on_1mib_stack(|| {
        #[cfg(debug_assertions)]
        const NESTED_FNS: usize = 5;
        #[cfg(not(debug_assertions))]
        const NESTED_FNS: usize = 55;

        let engine = Engine::builder()
            .instruction_budget(2_000_000)
            .heap_limit(32 * 1024 * 1024)
            .stack_limit(256)
            .build();
        let mut ctx = engine.create_context().unwrap();

        let expected = (NESTED_FNS + 1).to_string();

        // Expresiones de función anidadas.
        let mut nested_expr = String::from("1");
        for i in (0..NESTED_FNS).rev() {
            nested_expr = format!("(function f{i}(x){{ return {nested_expr} + x; }})(1)");
        }
        let out_expr = engine.eval_in(&mut ctx, &nested_expr).unwrap();
        assert_eq!(ctx.format_value(out_expr), expected);

        // Declaraciones de función anidadas con closure.
        let mut nested_decl = String::from("var x0 = 1;\n");
        for i in 1..=NESTED_FNS {
            nested_decl.push_str(&format!("function d{i}() {{\n"));
        }
        nested_decl.push_str(&format!("return x0 + {NESTED_FNS};\n"));
        for i in (1..=NESTED_FNS).rev() {
            nested_decl.push_str(&format!("}} return d{i}();\n"));
        }
        let nested_decl = nested_decl.replacen("return d1();", "d1();", 1);
        let out_decl = engine.eval_in(&mut ctx, &nested_decl).unwrap();
        assert_eq!(ctx.format_value(out_decl), expected);

        // Arrows anidadas.
        let mut nested_arrow = String::from("1");
        for _ in 0..NESTED_FNS {
            nested_arrow = format!("(v => v + ({nested_arrow}))(1)");
        }
        let out_arrow = engine.eval_in(&mut ctx, &nested_arrow).unwrap();
        assert_eq!(ctx.format_value(out_arrow), expected);

        // 600 llamadas `.then()` literales encadenadas (antes fallaba en 254).
        let mut chain = String::from("var chainRes = 0; Promise.resolve(0)");
        for _ in 0..600 {
            chain.push_str(".then(x => x + 1)");
        }
        chain.push_str(".then(x => { chainRes = x; });");
        engine.eval_in(&mut ctx, &chain).unwrap();
        let _ = engine.poll_jobs(&mut ctx, 2000);
        let out_chain = engine.eval_in(&mut ctx, "chainRes").unwrap();
        assert_eq!(ctx.format_value(out_chain), "600");

        // 1000 `.then()` construidas en bucle.
        engine
            .eval_in(
                &mut ctx,
                "var loopRes = 0; var pr = Promise.resolve(0); for (var i = 0; i < 1000; i++) { pr = pr.then(x => x + 1); } pr.then(x => { loopRes = x; });",
            )
            .unwrap();
        let _ = engine.poll_jobs(&mut ctx, 4000);
        let out_loop = engine.eval_in(&mut ctx, "loopRes").unwrap();
        assert_eq!(ctx.format_value(out_loop), "1000");

        // Anidamiento patológico (2000) sigue devolviendo SyntaxError controlado en 1 MiB.
        let path_fn = format!(
            "{}1{}",
            "(function(){return ".repeat(2000),
            "})()".repeat(2000)
        );
        assert!(matches!(engine.eval(&path_fn), Err(Error::SyntaxError(_))));
    });
}

#[test]
fn au3_13_deep_destructuring_subprocess_never_aborts() {
    if let Ok(kind) = std::env::var("NEGU_AU3_13_CASE") {
        let depth: usize = std::env::var("NEGU_AU3_13_DEPTH").unwrap().parse().unwrap();
        let src = match kind.as_str() {
            "arr" => format!("var {}x{} = 1;", "[".repeat(depth), "]".repeat(depth)),
            "obj" => format!("var {}a:x{} = {{}};", "{".repeat(depth), "}".repeat(depth)),
            "assign" => format!("({}x{} = 1);", "[".repeat(depth), "]".repeat(depth)),
            _ => panic!("caso desconocido"),
        };
        run_on_1mib_stack(move || {
            let engine = Engine::builder()
                .instruction_budget(500_000)
                .heap_limit(16 * 1024 * 1024)
                .build();
            match engine.eval(&src) {
                Ok(_) | Err(Error::SyntaxError(_)) | Err(Error::UncaughtException { .. }) => {}
                Err(other) => panic!("error inesperado: {other:?}"),
            }
        });
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let timeout = std::time::Duration::from_secs(10);
    for kind in ["arr", "obj", "assign"] {
        for depth in [50usize, 100, 300, 1000, 5000, 20000] {
            let mut child = Command::new(&exe)
                .arg("--exact")
                .arg("au3_13_deep_destructuring_subprocess_never_aborts")
                .arg("--nocapture")
                .env("NEGU_AU3_13_CASE", kind)
                .env("NEGU_AU3_13_DEPTH", depth.to_string())
                .spawn()
                .unwrap();
            let start = std::time::Instant::now();
            let status = loop {
                if let Some(st) = child.try_wait().unwrap() {
                    break st;
                }
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("timeout en subproceso kind={kind}, depth={depth}");
                }
                thread::sleep(std::time::Duration::from_millis(20));
            };
            assert!(
                status.success(),
                "subproceso falló para kind={kind}, depth={depth}: {status:?}"
            );
        }
    }
}

#[test]
fn au3_3_new_target() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            function F() { return new.target; }
            function FArrow() { return (() => new.target)(); }
            class A {
                constructor() {
                    this.nt = new.target;
                    this.ntArrow = (() => new.target)();
                }
            }
            class B extends A {}
            const a = new A();
            const b = new B();
            const rc = Reflect.construct(A, [], B);
            [
                F() === undefined,
                new F() === F,
                FArrow() === undefined,
                new FArrow() === FArrow,
                a.nt === A,
                a.ntArrow === A,
                b.nt === B,
                b.ntArrow === B,
                rc.nt === B,
                rc instanceof B,
                Object.getPrototypeOf(rc) === B.prototype,
            ].join(",");
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "true,true,true,true,true,true,true,true,true,true,true"
    );

    for bad in [
        "new.target",
        "var x = new.target;",
        "eval('new.target')",
        "(() => new.target)()",
    ] {
        // Nota: `(() => new.target)()` fuera de función regular debe ser SyntaxError.
        if bad.starts_with("eval") {
            let err = engine.eval(bad);
            assert!(
                matches!(err, Err(Error::UncaughtException { ref name, .. }) if name == "SyntaxError"),
                "se esperaba SyntaxError para `{bad}`, se obtuvo: {err:?}"
            );
        } else {
            let err = engine.eval(bad);
            assert!(
                matches!(err, Err(Error::SyntaxError(_))),
                "se esperaba SyntaxError para `{bad}`, se obtuvo: {err:?}"
            );
        }
    }
}

#[test]
fn au3_7_extends_array_map_set() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            class MyArr extends Array {
                constructor(...xs) {
                    super(...xs);
                    this.tag = "arr";
                }
                sum() {
                    let s = 0;
                    for (let i = 0; i < this.length; i++) s += this[i];
                    return s;
                }
            }
            const ma = new MyArr(1, 2, 3);
            ma.push(4);

            class MyMap extends Map {
                constructor(entries) {
                    super(entries);
                    this.tag = "map";
                }
                hasKey(k) { return this.has(k); }
            }
            const mm = new MyMap(new Set([["a", 1], ["b", 2]]));
            mm.set("c", 3);

            class MySet extends Set {
                constructor(vals) {
                    super(vals);
                    this.tag = "set";
                }
            }
            const ms = new MySet("aba");
            ms.add("c");

            class MyErr extends Error {
                constructor(m) {
                    super(m);
                    this.name = "MyErr";
                }
            }
            const me = new MyErr("boom");

            let mapCallErr = "";
            try { Map(); } catch (e) { mapCallErr = e.name; }
            let setCallErr = "";
            try { Set(); } catch (e) { setCallErr = e.name; }

            class BadThis extends ABase {}
            function ABase() {}
            class BadDerived extends ABase {
                constructor() {
                    this.x = 1;
                    super();
                }
            }
            let tdzErr = "";
            try { new BadDerived(); } catch (e) { tdzErr = e.name; }

            [
                ma instanceof MyArr,
                ma instanceof Array,
                Object.getPrototypeOf(ma) === MyArr.prototype,
                ma.length,
                ma.sum(),
                ma.tag,
                mm instanceof MyMap,
                mm instanceof Map,
                Object.getPrototypeOf(mm) === MyMap.prototype,
                mm.size,
                mm.get("b"),
                mm.hasKey("c"),
                mm.tag,
                ms instanceof MySet,
                ms instanceof Set,
                Object.getPrototypeOf(ms) === MySet.prototype,
                ms.size,
                ms.has("b"),
                ms.tag,
                me instanceof MyErr,
                me instanceof Error,
                Object.getPrototypeOf(me) === MyErr.prototype,
                me.name + ":" + me.message,
                mapCallErr,
                setCallErr,
                tdzErr,
            ].join(",");
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "true,true,true,4,10,arr,true,true,true,3,2,true,map,true,true,true,3,true,set,true,true,true,MyErr:boom,TypeError,TypeError,ReferenceError"
    );
}

#[test]
fn au3_2_math_random_capability() {
    use std::cell::Cell;
    use std::rc::Rc;

    // Sin capacidad RNG inyectada -> TypeError limpio.
    let engine = Engine::new(200_000);
    let mut ctx_no_rng = engine.create_context().unwrap();
    let err = engine.eval_in(&mut ctx_no_rng, "Math.random()");
    assert!(
        matches!(err, Err(Error::UncaughtException { ref name, .. }) if name == "TypeError"),
        "se esperaba TypeError sin RNG, se obtuvo: {err:?}"
    );

    // Con RNG inyectado: determinismo + normalización de valores fuera de rango.
    let seq = [0.25, -5.0, 1.0, 2.5, f64::NAN, f64::INFINITY, 0.75];
    let idx = Rc::new(Cell::new(0usize));
    let idx_cb = Rc::clone(&idx);
    let mut ctx = engine.create_context().unwrap();
    ctx.set_random(Rc::new(move || {
        let i = idx_cb.get();
        idx_cb.set((i + 1) % seq.len());
        seq[i]
    }));
    let out = engine
        .eval_in(
            &mut ctx,
            "var r=[]; for (var i=0;i<7;i++) r.push(Math.random()); r.map(x => x >= 0 && x < 1).join(',') + '|' + r[0] + '|' + r[6];",
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "true,true,true,true,true,true,true|0.25|0.75"
    );
}

#[test]
fn au3_4_string_substr() {
    let engine = Engine::new(200_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            [
                "abcdef".substr(1, 2),
                "abcdef".substr(2),
                "abcdef".substr(-3, 2),
                "abcdef".substr(-20, 2),
                "abcdef".substr(2, 0),
                "abcdef".substr(2, -1),
                "abcdef".substr(10, 5),
                "abcdef".substr(NaN, 2),
                "abcdef".substr(1, Infinity),
            ].join("|");
            "#,
        )
        .unwrap();
    assert_eq!(ctx.format_value(out), "bc|cdef|de|ab||||ab|bcdef");
}

#[test]
fn au3_5_string_normalize() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            const eAcute = "e\u0301";
            const comp = "\u00e9";
            const fi = "\ufb01";
            const hangul = "\u1112\u1161\u11ab";
            const hangulC = "\ud55c";
            const cccMix = "a\u0323\u0302";
            const cccRef = "a\u0302\u0323";
            const lone = "\ud800e\u0301\udc00";
            [
                eAcute.normalize() === comp,
                eAcute.normalize("NFC") === comp,
                comp.normalize("NFD") === eAcute,
                fi.normalize("NFKC") === "fi",
                fi.normalize("NFKD") === "fi",
                hangul.normalize("NFC") === hangulC,
                hangulC.normalize("NFD") === hangul,
                cccRef.normalize("NFD") === cccMix,
                lone.normalize("NFC") === "\ud800\u00e9\udc00",
                "\u0385".normalize("NFKD") === " \u0308\u0301",
            ].join(",");
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "true,true,true,true,true,true,true,true,true,true"
    );

    for bad in ["'BAD'", "''", "'nfc'"] {
        let src = format!("'a'.normalize({bad})");
        let err = engine.eval(&src);
        assert!(
            matches!(err, Err(Error::UncaughtException { ref name, .. }) if name == "RangeError"),
            "se esperaba RangeError para `{src}`, se obtuvo: {err:?}"
        );
    }
}

#[test]
fn au3_8_for_in_prototype_and_shadowing() {
    let engine = Engine::new(300_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            const proto = { p1: 1, shadowed: 2, p2: 3 };
            const obj = { 2: "b", 0: "a", own: 4 };
            Object.setPrototypeOf(obj, proto);
            Object.defineProperty(obj, "shadowed", { value: 99, enumerable: false });
            Object.defineProperty(obj, "hidden", { value: 100, enumerable: false });
            const keys = [];
            for (const k in obj) keys.push(k);

            const sKeys = [];
            for (const k in "hi") sKeys.push(k);

            const px = new Proxy({ a: 1, b: 2 }, {
                ownKeys() { return ["b", "a"]; },
                getOwnPropertyDescriptor(t, k) {
                    return { value: t[k], enumerable: k === "b", configurable: true };
                }
            });
            const pKeys = [];
            for (const k in px) pKeys.push(k);

            keys.join(",") + "|" + sKeys.join(",") + "|" + pKeys.join(",");
            "#,
        )
        .unwrap();
    assert_eq!(ctx.format_value(out), "0,2,own,p1,p2|0,1|b");
}

#[test]
fn au3_10_json_parse_syntax_error() {
    let engine = Engine::new(200_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            let e1 = "";
            try { JSON.parse("{bad"); } catch (e) { e1 = e.name; }
            let e2 = "";
            try { JSON.parse({ toString() { throw new RangeError("ts"); } }); } catch (e) { e2 = e.name + ":" + e.message; }
            let e3 = "";
            try { JSON.parse('{"a":1}', function() { throw new TypeError("rev"); }); } catch (e) { e3 = e.name + ":" + e.message; }
            [e1, e2, e3].join("|");
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "SyntaxError|RangeError:ts|TypeError:rev"
    );
}

#[test]
fn au3_11_unicode_string_iteration() {
    let engine = Engine::new(200_000);
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
            const s = "A😀B";
            const fo = [];
            for (const c of s) fo.push(c.codePointAt(0));
            const sp = [...s].map(c => c.codePointAt(0));
            const af = Array.from(s).map(c => c.codePointAt(0));
            const lone = "X\ud800Y";
            const loneArr = [...lone].map(c => c.charCodeAt(0));
            [s.length, fo.length, fo.join(","), sp.join(","), af.join(","), loneArr.join(",")].join("|");
            "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(out),
        "4|3|65,128512,66|65,128512,66|65,128512,66|88,55296,89"
    );
}

#[test]
fn deep_branches_and_arrows_return_syntax_error() {
    const CASE: &str = "NEGU_DEEP_EXPR_CASE";
    if let Ok(case) = std::env::var(CASE) {
        run_on_1mib_stack(move || {
            let engine = Engine::new(500_000);
            let expr = match case.as_str() {
                "then" => format!("{}0{}", "1?".repeat(10_000), ":0".repeat(10_000)),
                "else" => format!("{}0", "1?0:".repeat(10_000)),
                _ => format!("{}0", "x=>".repeat(10_000)),
            };
            assert!(matches!(engine.eval(&expr), Err(Error::SyntaxError(_))));
            let mut ctx = engine.create_context().unwrap();
            let src = format!(
                "var result; try {{ eval('{expr}') }} catch (e) {{ result = e.name }} result;"
            );
            let value = engine.eval_in(&mut ctx, &src).unwrap();
            assert_eq!(ctx.format_value(value), "SyntaxError");
        });
        return;
    }
    for case in ["then", "else", "arrow"] {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "deep_branches_and_arrows_return_syntax_error"])
            .env(CASE, case)
            .status()
            .unwrap();
        assert!(status.success(), "{case}: {status}");
    }
}

#[test]
fn audit_semantics() {
    let mut failures = Vec::new();
    for (key, src) in [
        (
            "named",
            "var X = class Y { static f(){ return new Y() } }; X.f() instanceof X && typeof Y === 'undefined'",
        ),
        (
            "frozen",
            "var a=Object.freeze([1]), ok=false; try { a.push(2) } catch(e) {ok=e instanceof TypeError} ok && a.length===1",
        ),
        ("entries", "Object.fromEntries(new Map([['q',1]])).q === 1"),
        (
            "await",
            "var val; (async function(){ val = await { then(r){r(7)} } })();",
        ),
        ("static", "class A { static = 1; } new A().static === 1"),
        ("defaults", "(({a:{b=5}={}}={})=>b)()===5"),
    ] {
        let engine = Engine::new(500_000);
        let mut ctx = engine.create_context().unwrap();
        let result = engine.eval_in(&mut ctx, src).and_then(|v| {
            if key == "await" {
                engine.poll_jobs(&mut ctx, 100)?;
                engine.eval_in(&mut ctx, "val===7")
            } else {
                Ok(v)
            }
        });
        if !matches!(result, Ok(v) if ctx.format_value(v)=="true") {
            failures.push((key, format!("{result:?}")));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn await_thenable_job_semantics() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    engine
        .eval_in(
            &mut ctx,
            r#"
        var log = "";
        (async function(){
          var t = {then(r,j){ log+="b"; r({then(r){r(7)}}); j(8); throw 9; }};
          var v = await t; log += v;
          try { await {then(){throw 3}} } catch(e) {log+=e}
          try { await {get then(){throw 4}} } catch(e) {log+=e}
        })();
        log+="a";
    "#,
        )
        .unwrap();
    engine.poll_jobs(&mut ctx, 100).unwrap();
    let val = engine.eval_in(&mut ctx, "log").unwrap();
    assert_eq!(ctx.format_value(val), "ab734");
}

#[test]
fn locale_methods_and_iterator_map() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    for (src, expected) in [
        ("'hola'.toLocaleUpperCase()", "HOLA"),
        ("typeof new Date(0).toLocaleDateString()", "string"),
        (
            "var n=0; var it=[2,3].values().map((v,i)=>{n++;return v+i}); var before=n; [before,it.next().value,it.next().value,it.next().done,n].join(',')",
            "0,2,4,true,2",
        ),
    ] {
        let result = engine.eval_in(&mut ctx, src).unwrap();
        assert_eq!(ctx.format_value(result), expected);
    }
}
