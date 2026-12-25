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
