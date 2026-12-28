#![cfg(feature = "compiler")]

//! Pruebas de reproducción y regresión de la Etapa H (`H1`–`H6`).

extern crate alloc;

use alloc::rc::Rc;
use negu_engine::{Engine, Error, ExecutionTier, HeapConfig, Nano, Value};

fn eval_str(src: &str) -> String {
    let engine = Engine::builder().instruction_budget(20_000_000).build();
    let mut ctx = engine.create_context().expect("context");
    let v = engine.eval_in(&mut ctx, src).expect("eval");
    let out = ctx.format_value(v);
    engine.poll_jobs(&mut ctx, 10_000).expect("poll");
    out
}

#[test]
fn h1_set_prototype_reuses_empty_root_shape_and_preserves_descriptors() {
    let engine = Engine::builder().instruction_budget(20_000_000).build();
    let mut ctx = engine.create_context().expect("context");
    let before = ctx.heap.shapes.len();
    let v = engine
        .eval_in(
            &mut ctx,
            r#"
            var proto = { inherited: 10, shadow: 1 };
            var objs = [];
            for (var i = 0; i < 500; i++) {
                var o = {};
                Object.setPrototypeOf(o, proto);
                objs.push(o);
            }
            var d = {};
            Object.defineProperty(d, "ro", { value: 7, writable: false, enumerable: true, configurable: true });
            d["10"] = "ten";
            d["2"] = "two";
            d.a = 1;
            var keys = Object.keys(d).join(",");
            d.shadow = 99;
            delete d.shadow;
            var s = objs[499].inherited;
            var desc = Object.getOwnPropertyDescriptor(d, "ro");
            JSON.stringify([s, keys, desc.writable, Object.getPrototypeOf(objs[0]) === proto, ("shadow" in d)]);
            "#,
        )
        .expect("eval");
    let after = ctx.heap.shapes.len();
    assert_eq!(ctx.format_value(v), "[10,\"2,10,ro,a\",false,true,false]");
    assert!(
        after - before < 30,
        "setPrototypeOf sobre objetos vacíos filtró shapes: {before} -> {after}"
    );
}

#[test]
fn h2_arrays_distinguish_holes_from_undefined_and_keep_sort_effects() {
    let out = eval_str(
        r#"
        var a = new Array(3);
        a[1] = undefined;
        var seen = [];
        a.forEach(function(v, i) { seen.push(i + ":" + v); });
        var calls = 0;
        var b = [3, 1, 2];
        b.sort(function(x, y) { calls++; return x - y; });
        var s = [1, 2, 3].slice(1, 3);
        JSON.stringify([0 in a, 1 in a, 2 in a, seen.join(","), b.join(","), calls > 0, s.join(","), a.length]);
        "#,
    );
    assert_eq!(
        out,
        "[false,true,false,\"1:undefined\",\"1,2,3\",true,\"2,3\",3]"
    );
}

#[test]
fn h3_strings_handle_lone_surrogates_and_deep_ropes() {
    let out = eval_str(
        r#"
        var hi = "\uD800";
        var lo = "\uDC00";
        var s = "";
        for (var i = 0; i < 20000; i++) s += "x";
        JSON.stringify([hi === lo, hi.charCodeAt(0), lo.charCodeAt(0), s.length, s.charCodeAt(19999)]);
        "#,
    );
    assert_eq!(out, "[false,55296,56320,20000,120]");
}

#[test]
fn h4_function_decl_self_reference_matches_bigjs_and_decimaljs_pattern() {
    let out = eval_str(
        r#"
        function outer() {
            function F(n) {
                if (!(this instanceof F)) return new F(n);
                this.v = n;
            }
            F.prototype = { getV: function() { return this.v; } };
            return F;
        }
        var G = outer();
        var a = new G(7);
        var b = G(9);
        function outerMut() {
            function H() { return H.tag; }
            H.tag = 1;
            var saved = H;
            H = function() { return 42; };
            H.tag = 2;
            return saved() + ":" + H();
        }
        var exprRes = (function selfExpr(n) {
            try { selfExpr = 99; } catch (e) {}
            return typeof selfExpr;
        })(1);
        JSON.stringify([a.getV(), b.getV(), a instanceof G, outerMut(), exprRes]);
        "#,
    );
    assert_eq!(out, "[7,9,true,\"2:42\",\"function\"]");
}

#[test]
fn h5_promises_drain_fifo_handle_rejection_and_stabilize_memory() {
    let engine = Engine::builder()
        .instruction_budget(20_000_000)
        .max_jobs(256)
        .build();
    let mut ctx = engine.create_context().expect("context");
    let v = engine
        .eval_in(
            &mut ctx,
            r#"
            var log = [];
            Promise.resolve(1).then(function(x) { log.push("a" + x); return 2; }).then(function(y) { log.push("b" + y); });
            Promise.reject("boom").catch(function(e) { log.push("c:" + e); });
            "ok";
            "#,
        )
        .expect("eval");
    let _ = v;
    let drained = engine.poll_jobs(&mut ctx, 100).expect("poll");
    assert!(drained >= 3);
    let log = engine.eval_in(&mut ctx, "log.join(',')").expect("log");
    assert_eq!(ctx.format_value(log), "a1,c:boom,b2");
    let _ = ctx.collect_garbage();
    let base = ctx.heap_diagnostics().allocated_bytes;
    engine
        .eval_in(
            &mut ctx,
            "for (var i = 0; i < 200; i++) { Promise.resolve(i).then(function() {}); }",
        )
        .expect("burst");
    engine.poll_jobs(&mut ctx, 1000).expect("poll2");
    let _ = ctx.collect_garbage();
    let after = ctx.heap_diagnostics().allocated_bytes;
    assert!(
        after <= base + 4096,
        "promesas resueltas filtraron memoria: base={base}, after={after}"
    );
}

#[test]
fn h6_regexp_annex_b_escapes_and_catchable_in_instanceof() {
    let out = eval_str(
        r#"
        var r1 = "sec".replace(/\1/g, "X");
        var r2 = "\u0001a\u0002".replace(/\1/g, "X").replace(/\2/g, "Y");
        var r3 = /(a)\1/.test("aa");
        var r4 = /(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)\10/.test("abcdefghijj");
        var r5 = "bad";
        try { new RegExp("\\1", "u"); } catch (e) { r5 = e.name; }
        var inErr = "no";
        try { 1 in 2; } catch (e) { inErr = e.name; }
        var ioErr = "no";
        try { 1 instanceof 2; } catch (e) { ioErr = e.name; }
        var objErr = "no";
        try { ({}) instanceof ({}); } catch (e) { objErr = e.name; }
        function BadProto() {}
        BadProto.prototype = 42;
        var bpErr = "no";
        try { ({}) instanceof BadProto; } catch (e) { bpErr = e.name; }
        var custom = {};
        custom[Symbol.hasInstance] = function(v) { return v === 123; };
        var hi1 = 123 instanceof custom;
        var hi2 = 456 instanceof custom;
        var fpRes = 0 instanceof Function.prototype;
        JSON.stringify([r1, r2, r3, r4, r5, inErr, ioErr, objErr, bpErr, hi1, hi2, fpRes]);
        "#,
    );
    assert_eq!(
        out,
        "[\"sec\",\"XaY\",true,true,\"SyntaxError\",\"TypeError\",\"TypeError\",\"TypeError\",\"TypeError\",true,false,false]"
    );

    // En Nano, T0 y T1 `in`/`instanceof` también deben lanzar `TypeError` atrapable.
    let small = "var a = 'no', b = 'no'; try { 1 in 2; } catch (e) { a = e.name; } try { 1 instanceof 2; } catch (e) { b = e.name; } a + ':' + b;";
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let eng = Engine::builder()
            .instruction_budget(100_000)
            .execution_tier(tier)
            .build();
        let mut ctx = eng.create_context().expect("ctx");
        let v = eng.eval_in(&mut ctx, small).expect("eval");
        assert_eq!(ctx.format_value(v), "TypeError:TypeError");
    }
    let compiler = Engine::new(100_000);
    let nbc = compiler.compile_to_nbc_compact(small).expect("nbc");
    let mut nano = Nano::new(100_000, HeapConfig::default()).expect("nano");
    let v = nano.run(nbc.into()).expect("nano run");
    assert_eq!(nano.format_value(v), "TypeError:TypeError");
}

#[test]
fn h6_gc_zeal_and_interrupt_in_sort_json_and_regexp() {
    let engine = Engine::builder().instruction_budget(20_000_000).build();
    let mut ctx = engine.create_context().expect("ctx");
    ctx.heap.set_gc_zeal(1);
    let v = engine
        .eval_in(
            &mut ctx,
            r#"
            var arr = [5, 2, 4, 1, 3];
            arr.sort(function(a, b) {
                if (a === 4 && arr.length === 5) arr.push(0);
                return a - b;
            });
            var obj = { a: 1 };
            Object.defineProperty(obj, "b", {
                enumerable: true,
                get: function() { obj.c = 9; return 2; }
            });
            var j = JSON.stringify(obj);
            var rep = "a1b2".replace(/\d/g, function(m) { return "[" + m + "]"; });
            j + "|" + rep + "|" + arr.length;
            "#,
        )
        .expect("zeal eval");
    assert_eq!(ctx.format_value(v), "{\"a\":1,\"b\":2}|a[1]b[2]|6");

    let mut ctx2 = engine.create_context().expect("ctx2");
    let ih = ctx2.interrupt_handle();
    let calls = Rc::new(core::cell::Cell::new(0u32));
    let calls_cb = Rc::clone(&calls);
    let ih_cb = ih.clone();
    ctx2.register_native(
        "tick",
        0,
        Rc::new(move |_, _, _| {
            let n = calls_cb.get() + 1;
            calls_cb.set(n);
            if n == 2 {
                ih_cb.request_interrupt();
            }
            Ok(Value::UNDEFINED)
        }),
    )
    .expect("tick");
    let err = engine
        .eval_in(
            &mut ctx2,
            "var x = [4,3,2,1]; x.sort(function(a, b) { tick(); return a - b; });",
        )
        .expect_err("expected interrupt");
    assert!(matches!(err, Error::Interrupted), "got {err:?}");
}
