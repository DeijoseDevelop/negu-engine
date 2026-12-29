#![cfg(feature = "compiler")]

use std::sync::Arc;

use negu_engine::{Engine, Error, ExecutionTier};

fn eval_both_tiers(src: &str) -> String {
    let eng_t0 = Engine::builder()
        .execution_tier(ExecutionTier::T0)
        .instruction_budget(2_000_000)
        .build();
    let eng_t1 = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(2_000_000)
        .build();
    let nbc = eng_t1.compile_to_nbc(src).expect("compile");
    let m0 = eng_t0.load_nbc(&nbc).expect("load t0");
    let m1 = eng_t1.load_nbc(&nbc).expect("load t1");
    let mut c0 = eng_t0.create_context().expect("ctx t0");
    let mut c1 = eng_t1.create_context().expect("ctx t1");
    let v0 = eng_t0.run_module(&mut c0, Arc::clone(&m0)).expect("run t0");
    let v1 = eng_t1.run_module(&mut c1, Arc::clone(&m1)).expect("run t1");
    let s0 = c0.format_value(v0);
    let s1 = c1.format_value(v1);
    assert_eq!(s0, s1, "divergencia entre T0 y T1");
    s1
}

#[test]
fn symbols_are_hidden_from_enumerators_and_visible_via_symbols_api() {
    let out = eval_both_tiers(
        r#"
        const s1 = Symbol("k");
        const s2 = Symbol.for("shared");
        const s3 = Symbol.for("shared");
        const obj = { a: 1 };
        obj[s1] = 10;
        obj[s2] = 20;
        let forInKeys = [];
        for (const k in obj) { forInKeys.push(k); }
        JSON.stringify([
            typeof s1,
            s1 === Symbol("k"),
            s2 === s3,
            Symbol.keyFor(s2),
            Symbol.keyFor(s1) === undefined,
            Object.keys(obj),
            Object.getOwnPropertyNames(obj),
            forInKeys,
            Object.getOwnPropertySymbols(obj).length,
            Reflect.ownKeys(obj).length,
            obj[s1],
            obj[s2]
        ]);
        "#,
    );
    assert_eq!(
        out,
        r#"["symbol",false,true,"shared",true,["a"],["a"],["a"],2,3,10,20]"#
    );
}

#[test]
fn maps_sets_and_weak_collections_work_with_same_value_zero() {
    let out = eval_both_tiers(
        r#"
        const m = new Map();
        m.set(NaN, "nan");
        m.set(-0, "zero");
        m.set("k", 42);
        let mSum = 0;
        for (const pair of m) {
            if (pair[0] === "k") mSum += pair[1];
        }
        const s = new Set([1, 2, 2, NaN, NaN, -0, +0]);
        let sCount = 0;
        for (const v of s) { sCount++; }

        const wm = new WeakMap();
        const ws = new WeakSet();
        const key = { id: 7 };
        wm.set(key, "secret");
        ws.add(key);

        let threw = false;
        try { wm.set(123, "bad"); } catch (e) { threw = e.name === "TypeError"; }

        JSON.stringify([
            m.get(NaN),
            m.get(+0),
            m.size,
            mSum,
            s.size,
            sCount,
            s.has(NaN),
            wm.get(key),
            ws.has(key),
            threw
        ]);
        "#,
    );
    assert_eq!(out, r#"["nan","zero",3,42,4,4,true,"secret",true,true]"#);
}

#[test]
fn bigint_arithmetic_bitwise_comparisons_and_errors() {
    let out = eval_both_tiers(
        r#"
        const a = 123456789012345678901234567890n;
        const b = 987654321098765432109876543210n;
        const sum = (a + b).toString();
        const hex = 0xffn;
        const bits = (hex & 0x0fn) | 0x30n;
        let mixErr = false;
        try { const x = 1n + 1; } catch (e) { mixErr = e.name === "TypeError"; }
        let div0Err = false;
        try { const y = 10n / 0n; } catch (e) { div0Err = e.name === "RangeError"; }
        let ushrErr = false;
        try { const z = 8n >>> 1n; } catch (e) { ushrErr = e.name === "TypeError"; }
        let shiftHuge = false;
        try { const w = 1n << 2000000n; } catch (e) { shiftHuge = e.name === "RangeError"; }
        JSON.stringify([
            typeof a,
            sum,
            bits.toString(16),
            10n == 10,
            10n === 10,
            9n < 10,
            BigInt.asUintN(8, -1n).toString(),
            BigInt.asIntN(8, 128n).toString(),
            mixErr,
            div0Err,
            ushrErr,
            shiftHuge
        ]);
        "#,
    );
    assert_eq!(
        out,
        r#"["bigint","1111111110111111111011111111100","3f",true,false,true,"255","-128",true,true,true,true]"#
    );
}

#[test]
fn array_buffer_dataview_and_typed_arrays() {
    let out = eval_both_tiers(
        r#"
        const buf = new ArrayBuffer(8);
        const dv = new DataView(buf);
        dv.setUint32(0, 0x04030201, true);
        dv.setFloat32(4, 2.5, true);
        const u8 = new Uint8Array(buf, 0, 4);
        const clamped = new Uint8ClampedArray([300, -5, 12.6]);
        let sum = 0;
        for (const x of u8) { sum += x; }
        JSON.stringify([
            ArrayBuffer.isView(u8),
            ArrayBuffer.isView(dv),
            buf.byteLength,
            u8[0],
            u8[3],
            sum,
            dv.getFloat32(4, true),
            clamped[0],
            clamped[1],
            clamped[2]
        ]);
        "#,
    );
    assert_eq!(out, r#"[true,true,8,1,4,10,2.5,255,0,13]"#);
}

#[test]
fn proxy_traps_bypass_ic_and_revocable_throws() {
    let out = eval_both_tiers(
        r#"
        const target = { x: 1 };
        const logs = [];
        const p = new Proxy(target, {
            get(t, k) { logs.push("get:" + k); return t[k] * 10; },
            set(t, k, v) { logs.push("set:" + k); t[k] = v + 1; return true; },
            has(t, k) { return k === "secret" || (k in t); },
            deleteProperty(t, k) { logs.push("del:" + k); return delete t[k]; }
        });
        let total = 0;
        for (let i = 0; i < 5; i++) { total += p.x; }
        p.y = 4;
        const hasSecret = "secret" in p;
        delete p.x;

        const r = Proxy.revocable({ a: 9 }, {});
        const before = r.proxy.a;
        r.revoke();
        let revokedErr = false;
        try { const bad = r.proxy.a; } catch (e) { revokedErr = e.name === "TypeError"; }

        JSON.stringify([total, target.y, hasSecret, before, revokedErr, logs.length]);
        "#,
    );
    assert_eq!(out, r#"[50,5,true,9,true,7]"#);
}

#[test]
fn regexp_literals_methods_and_redos_budget() {
    let out = eval_both_tiers(
        r##"
        const re = /(\w+)\s+\1(?=!|$)/i;
        const m = re.exec("hi HI!");
        const g = /[0-9]+/g;
        const matches = "a12 b34 c5".match(g);
        const idx = "hello world".search(/world/);
        const rep = "a1b2".replace(/\d/g, "#");
        const parts = "x, y; z".split(/\s*[,;]\s*/);
        JSON.stringify([m[0], m[1], m.index, matches, idx, rep, parts]);
        "##,
    );
    assert_eq!(
        out,
        r#"["hi HI","hi",0,["12","34","5"],6,"a#b#",["x","y","z"]]"#
    );

    let eng = Engine::builder().instruction_budget(10_000).build();
    let err = eng
        .eval(r#"/(a+)+$/.test("aaaaaaaaaaaaaaaaaaaaaaaaaaaaX");"#)
        .unwrap_err();
    assert_eq!(err, Error::BudgetExceeded);
}

#[test]
fn weak_map_gc_collects_dead_keys_from_js() {
    let eng = Engine::new(200_000);
    let mut ctx = eng.create_context().expect("ctx");
    let v = eng
        .eval_in(
            &mut ctx,
            r#"
            const wm = new WeakMap();
            let live = { k: 1 };
            wm.set(live, "ok");
            for (let i = 0; i < 50; i++) {
                const temp = { i: i };
                wm.set(temp, { big: i });
            }
            wm.get(live);
            "#,
        )
        .expect("eval");
    assert_eq!(ctx.format_value(v), "ok");
    let before = ctx.heap_stats().live_objects;
    let reclaimed = ctx.collect_garbage();
    let after = ctx.heap_stats().live_objects;
    assert!(
        reclaimed > 0 || after < before,
        "GC debe recolectar entradas muertas"
    );
}

#[test]
fn phase_b_syntax_destructuring_promise_regexp_set_and_arrays() {
    let out = eval_both_tiers(
        r#"
        // Escapes Unicode en identificadores y claves de propiedad
        var \u0061 = 10;
        var escObj = { v\u0061r: 20 };
        var escOk = a === 10 && escObj.var === 20;

        // Métodos generadores, async, async* y accessors computados en objetos
        var ak = "acc";
        var om = {
            *g() { yield 1; yield 2; },
            async af() { return 7; },
            async *ag() { yield 9; },
            get [ak]() { return 42; },
            set [ak](v) { this._v = v; },
        };
        om.acc = 99;
        var omOk = [...om.g()].join(",") === "1,2" && om.acc === 42 && om._v === 99;

        // Campos de instancia en clases derivadas se inicializan tras super()
        class Base {
            constructor(v) { this.baseVal = v; }
        }
        class Sub extends Base {
            derived = this.baseVal * 2;
            constructor(v) { super(v); }
        }
        var subInst = new Sub(5);
        var clsOk = subInst.derived === 10;

        // Destructuring con iteradores, [] = null, IteratorClose y ...rest
        var closedEarly = 0;
        var closedErr = 0;
        function makeIter(onClose) {
            var i = 0;
            return {
                [Symbol.iterator]() {
                    return {
                        next() { return i < 4 ? { value: ++i, done: false } : { value: undefined, done: true }; },
                        return() { onClose(); return { done: true }; }
                    };
                }
            };
        }
        var [d1, d2] = makeIter(() => { closedEarly++; });
        try {
            var [e1 = (() => { throw new Error("boom"); })()] = makeIter(() => { closedErr++; });
        } catch (e) {}
        var [r1, ...rest] = makeIter(() => {});
        var nullErr = "";
        try { var [] = null; } catch (e) { nullErr = e.name; }

        // SetFunctionName
        var myFn = function() {};
        var myObj = { m() {}, get x() { return 1; }, set x(v) {} };
        var dName = Object.getOwnPropertyDescriptor(myObj, "x");

        // BigInt y coerción numérica en ++/--
        let bi = 1n;
        let biOld = bi++;
        let biPre = ++bi;
        let biDec = --bi;
        let biPost = bi--;
        let s = "5";
        let sOld = s++;
        let sNew = s;

        // RegExp flags y [Symbol.*] + objetos custom en String.prototype.*
        var re = /(?<k>a)/gimsyd;
        var reFlags = [re.global, re.ignoreCase, re.multiline, re.dotAll, re.sticky, re.hasIndices].join(",");
        var customMatcher = {
            [Symbol.match](x) { return "M:" + x; },
            [Symbol.search](x) { return 77; },
            [Symbol.replace](x, y) { return "R:" + x + ":" + y; },
            [Symbol.split](x, l) { return [x, l]; },
        };
        var symReOk = "hi".match(customMatcher) === "M:hi"
            && "hi".search(customMatcher) === 77
            && "hi".replace(customMatcher, "!") === "R:hi:!"
            && "hi".split(customMatcher, 3).join(",") === "hi,3";

        // ES2025 Set.prototype methods con Set y set-like
        var sA = new Set([1, 2, 3]);
        var sB = new Set([2, 3, 4]);
        var like = {
            size: 2,
            has(v) { return v === 2 || v === 4; },
            *keys() { yield 2; yield 4; },
        };
        var setOk = [
            [...sA.union(sB)].join(","),
            [...sA.intersection(sB)].join(","),
            [...sA.difference(sB)].join(","),
            [...sA.symmetricDifference(sB)].join(","),
            new Set([2, 3]).isSubsetOf(sA),
            sA.isSupersetOf(like) === false,
            sA.isDisjointFrom(new Set([5, 6])),
            [...sA.intersection(like)].join(","),
        ].join("|");

        // Array.from con thisArg e iterable, concat con Symbol.isConcatSpreadable
        var afObj = { mul: 10 };
        var af = Array.from(makeIter(() => {}), function(x) { return x * this.mul; }, afObj);
        var spreadObj = { 0: "a", 1: "b", length: 2, [Symbol.isConcatSpreadable]: true };
        var cc = [0].concat(spreadObj);
        var nonSpread = [1, 2];
        nonSpread[Symbol.isConcatSpreadable] = false;
        var cc2 = [0].concat(nonSpread);

        // TypedArray fill/set/slice/subarray con solapamiento y RangeError
        var ta = new Uint8Array([1, 2, 3, 4, 5]);
        ta.set(ta.subarray(0, 3), 1);
        var taFilled = new Uint8Array([0, 0, 0, 0]).fill(9, 1, 3);
        var taRange = "";
        try { ta.set([1, 2, 3], 4); } catch (e) { taRange = e.name; }

        JSON.stringify([
            escOk, omOk, clsOk,
            d1, d2, closedEarly, closedErr, r1, rest.join(","), nullErr,
            myFn.name, myObj.m.name, dName.get.name, dName.set.name,
            biOld.toString(), biPre.toString(), biDec.toString(), biPost.toString(), bi.toString(),
            sOld, sNew,
            reFlags, symReOk,
            setOk,
            af.join(","), cc.join(","), cc2.length,
            ta.join(","), taFilled.join(","), taRange,
        ]);
        "#,
    );
    assert_eq!(
        out,
        r#"[true,true,true,1,2,1,1,1,"2,3,4","TypeError","myFn","m","get x","set x","1","3","2","2","1",5,6,"true,true,true,true,true,true",true,"1,2,3,4|2,3|1|1,4|true|true|true|2","10,20,30,40","0,a,b",2,"1,1,2,3,5","0,9,9,0","RangeError"]"#
    );

    let eng = Engine::new(200_000);
    for bad in [
        r#"var v\u0061r = 1;"#,
        r#"class A { constructor() {} constructor() {} }"#,
        r#"class B { async constructor() {} }"#,
        r#"class C { static prototype() {} }"#,
        r#"class D { #constructor() {} }"#,
        r#"class E { #x = 1; #x = 2; }"#,
        r#"class F { x = arguments; }"#,
        r#"class G { static { super(); } }"#,
    ] {
        assert!(
            eng.eval(bad).is_err(),
            "se esperaba SyntaxError para: {bad}"
        );
    }
}

#[test]
fn promise_combinators_follow_iterator_and_reject_on_abrupt() {
    let eng = Engine::new(500_000);
    let mut ctx = eng.create_context().expect("ctx");
    eng.eval_in(
        &mut ctx,
        r#"
        var res = [];
        Promise.all(new Set([Promise.resolve(1), 2])).then(v => res.push("all:" + v.join(",")));
        Promise.all(null).catch(e => res.push("null:" + e.name));
        Promise.allSettled([Promise.resolve("ok"), Promise.reject("no")]).then(v =>
            res.push("settled:" + v.map(x => x.status).join(","))
        );
        Promise.any([Promise.reject(1), Promise.resolve(9)]).then(v => res.push("any:" + v));
        Promise.race([Promise.resolve(42), Promise.reject(99)]).then(v => res.push("race:" + v));
        function BadCtor(exec) {
            exec(() => {}, e => res.push("custom:" + e.name));
        }
        Object.defineProperty(BadCtor, "resolve", {
            get() { throw new RangeError("bad-resolve"); },
        });
        Promise.all.call(BadCtor, [1]);
        "#,
    )
    .expect("eval");
    eng.poll_jobs(&mut ctx, 10_000).expect("poll");
    let got = eng.eval_in(&mut ctx, "res.join('|')").expect("read res");
    let s = ctx.format_value(got);
    assert!(s.contains("all:1,2"), "got={s}");
    assert!(s.contains("null:TypeError"), "got={s}");
    assert!(s.contains("settled:fulfilled,rejected"), "got={s}");
    assert!(s.contains("any:9"), "got={s}");
    assert!(s.contains("race:42"), "got={s}");
    assert!(s.contains("custom:RangeError"), "got={s}");
}

#[test]
fn concat_charges_sparse_indices_to_the_instruction_budget() {
    let engine = Engine::new(500);
    let result = engine.eval("[].concat({length: 10000, [Symbol.isConcatSpreadable]: true});");
    assert_eq!(result.err(), Some(Error::BudgetExceeded));
}

#[test]
fn concat_checks_safe_length_before_accessing_indices() {
    assert_eq!(
        eval_both_tiers(
            r#"
        let a = {length:Number.MAX_SAFE_INTEGER, [Symbol.isConcatSpreadable]:true,
                 get 0(){throw Error("index");}};
        let message = "";
        try { [1].concat(a); } catch (e) { message = e.name; }
        message;
    "#
        ),
        "TypeError"
    );
}

#[test]
fn immediate_and_fused_ops_preserve_coercion_and_signed_zero() {
    let src = r#"
        let n=2147483647, z=0, m=-4, s="x", t=2, a=[];
        if (t<3) a.push(n+1);
        if (t<=2) a.push(s+7);
        if (t>1) a.push(1/(z * -3));
        a.push(t>=2 ? 1/(m%2) : 1);
        a.push(t-127, t%0, m * -128);
        try { a.push(1n+1); } catch(e) { a.push(e.name); }
        a.join(",");
    "#;
    let e = Engine::new(10000);
    let code = negu_engine::disassemble(&e.load_nbc(&e.compile_to_nbc(src).unwrap()).unwrap());
    for name in [
        "ADD_I8",
        "SUB_I8",
        "MUL_I8",
        "REM_I8",
        "LT_JMP_FALSE",
        "LE_JMP_FALSE",
        "GT_JMP_FALSE",
        "GE_JMP_FALSE",
    ] {
        assert!(code.contains(name), "{name}");
    }
    assert_eq!(
        eval_both_tiers(src),
        "2147483648,x7,-Infinity,-Infinity,-125,NaN,512,TypeError"
    );
}

#[test]
fn push_through_draft_proxy_observes_set_traps() {
    assert_eq!(
        eval_both_tiers(
            r#"
        var data = [1], trace = "";
        var draft = new Proxy([], {
            get(t, k) { return data[k] },
            set(t, k, v) { trace += k + "|"; data[k] = v; return true }
        });
        var len = draft.push(2, 3);
        var blocked = new Proxy(draft, {set() {return false}});
        try { blocked.push(4) } catch (e) { trace += e instanceof TypeError }
        trace + ":" + data.join(",") + ":" + len
    "#
        ),
        "1|2|length|true:1,2,3:3"
    );
}

#[test]
fn is_array_unwraps_live_proxy_and_rejects_revoked_target() {
    assert_eq!(
        eval_both_tiers(
            r#"
        var pair = Proxy.revocable([], {});
        var outer = new Proxy(pair.proxy, {});
        var ok = Array.isArray(outer);
        pair.revoke();
        try { Array.isArray(outer); ok = false } catch (e) { ok = ok && e instanceof TypeError }
        ok
    "#
        ),
        "true"
    );
}

#[test]
fn proxy_keys_and_numeric_indices_share_array_storage() {
    assert_eq!(
        eval_both_tiers(
            r#"
        var a = [1];
        a["0"] = 2;
        a[0] = 3;
        a["1"] = 4;
        a["01"] = 99;
        var p = new Proxy(a, {});
        p.push(5);
        [a.length, a["0"], a[1], p.length, a[2], a["01"]].join("|")
    "#
        ),
        "3|3|4|3|5|99"
    );
}
