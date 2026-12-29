#![cfg(feature = "compiler")]

//! Pruebas diferenciales T0 vs T1 (`ADR-0020`): rutas rápidas `Int32`/overflow,
//! ICs monomórficas/polimórficas/megamórficas, invalidación `proto_epoch`,
//! presupuesto `ic_budget_bytes = 0` y ropes iterativos profundos con GC.

use negu_engine::{Engine, ExecutionTier};

fn eval_both_tiers_eq(src: &str, expected: &str) {
    for (name, tier, ic_budget) in [
        ("T0", ExecutionTier::T0, 0),
        ("T1-no-ic", ExecutionTier::T1, 0),
        ("T1", ExecutionTier::T1, 256 * 1024),
    ] {
        let engine = Engine::builder()
            .instruction_budget(50_000_000)
            .execution_tier(tier)
            .ic_budget_bytes(ic_budget)
            .build();
        let mut ctx = engine.create_context().unwrap();
        let val = engine.eval_in(&mut ctx, src).unwrap();
        assert_eq!(
            ctx.format_value(val),
            expected,
            "divergencia en {name}: {src}"
        );
    }
}

#[test]
fn t1_matches_t0_on_arithmetic_overflow_and_polymorphic_ics() {
    // Overflow Int32 -> Float64 y signo de -0.
    eval_both_tiers_eq(
        "var a = 2147483640; var b = 20; (a + b) + ':' + (0 * -1) + ':' + (1 / -0);",
        "2147483660:0:-Infinity",
    );
    eval_both_tiers_eq(
        "var s = 0; for (var i = 0; i < 1000; i++) { s += (i * 3 + 7) % 5; } s;",
        "2000",
    );
    // Monomórfico, polimórfico (4 shapes) y megamórfico (6 shapes).
    eval_both_tiers_eq(
        "\
        function readX(o) { return o.x; }
        var objs = [
            { x: 1 },
            { a: 0, x: 2 },
            { b: 0, c: 0, x: 3 },
            { d: 0, e: 0, f: 0, x: 4 },
            { g: 0, h: 0, i: 0, j: 0, x: 5 },
            { k: 0, l: 0, m: 0, n: 0, o: 0, x: 6 }
        ];
        var sum = 0;
        for (var r = 0; r < 50; r++) {
            for (var i = 0; i < objs.length; i++) sum += readX(objs[i]);
        }
        sum;",
        "1050",
    );
    // Transición de escritura y sobreescritura con IC.
    eval_both_tiers_eq(
        "\
        var arr = [];
        for (var i = 0; i < 200; i++) {
            var o = {};
            o.x = i;
            o.y = i * 2;
            o.x = o.x + 1;
            arr.push(o);
        }
        var sum = 0;
        for (var j = 0; j < arr.length; j++) sum += arr[j].x + arr[j].y;
        sum;",
        "59900",
    );
}

#[test]
fn proto_epoch_invalidates_prototype_inline_caches() {
    eval_both_tiers_eq(
        "\
        var proto = { v: 10 };
        var child = Object.create(proto);
        function getV(o) { return o.v; }
        var before = 0;
        for (var i = 0; i < 20; i++) before += getV(child);
        proto.v = 99;
        var after = 0;
        for (var i = 0; i < 20; i++) after += getV(child);
        var proto2 = { v: 7 };
        Object.setPrototypeOf(child, proto2);
        var afterSwap = getV(child);
        before + ':' + after + ':' + afterSwap;",
        "200:1980:7",
    );
}

#[test]
fn deep_rope_concat_survives_gc_and_flattens_iteratively() {
    let engine = Engine::builder()
        .instruction_budget(20_000_000)
        .execution_tier(ExecutionTier::T1)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let src = "\
        var s = '';
        for (var i = 0; i < 25000; i++) {
            s += 'ab';
        }
        var c = 0;
        for (var j = 0; j < s.length; j += 97) {
            c += s.charCodeAt(j);
        }
        s.length + ':' + c;";
    let before = engine.eval_in(&mut ctx, src).unwrap();
    let scope = ctx.roots.open_scope();
    ctx.roots.push(before);
    let _ = ctx.collect_garbage();
    assert_eq!(ctx.format_value(before), "50000:50310");
    ctx.roots.close_scope(scope);
    let after = engine.eval_in(&mut ctx, src).unwrap();
    assert_eq!(ctx.format_value(after), "50000:50310");

    // Verificamos también que un rope `Cons` sin aplanar sobrevive a GC y luego lee bien.
    let rope_src = "\
        var r = '';
        for (var k = 0; k < 2000; k++) r += 'xy';
        r;";
    let rope = engine.eval_in(&mut ctx, rope_src).unwrap();
    let scope2 = ctx.roots.open_scope();
    ctx.roots.push(rope);
    let _ = ctx.collect_garbage();
    let sh = rope.as_string().unwrap();
    assert_eq!(ctx.heap.string_len(sh).unwrap(), 4000);
    assert_eq!(
        ctx.heap.flatten_string(sh).unwrap().char_code_at(3999),
        Some(b'y' as u16)
    );
    ctx.roots.close_scope(scope2);
}

#[test]
fn invalidates_dictionary_and_prototype_stores() {
    eval_both_tiers_eq(
        "var x=1;function set(v){x=v;return x;}set(2);Object.defineProperty(globalThis,'x',{writable:false});set(3);",
        "2",
    );
    eval_both_tiers_eq(
        "var y=0;function set(o){o.x=9;}set({});Object.defineProperty(Object.prototype,'x',{set:function(v){y=v;}});set({});y;",
        "9",
    );
    eval_both_tiers_eq(
        "var a=[1,2],b=['x',null];function f(){let i='0';for(;i<2;i++){a[i]=i;b[i]=a[i];}i--;return i+b[1];} f();",
        "2",
    );
}
#[test]
fn dictionary_epoch() {
    let e = Engine::new(10000);
    let mut ctx = e.create_context().unwrap();
    e.eval_in(
        &mut ctx,
        "for(var i=0;i<80;i++){globalThis['p'+i]=i;}globalThis.temp55=1",
    )
    .unwrap();
    let before = ctx.heap.proto_epoch();
    e.eval_in(&mut ctx, "delete globalThis.temp55").unwrap();
    assert!(ctx.heap.proto_epoch() > before);
}

#[test]
fn g1_g6_lazy_ic_hits_megamorphic_and_exact_t0_parity() {
    let eng_t1 = Engine::builder()
        .instruction_budget(500_000)
        .execution_tier(ExecutionTier::T1)
        .ic_budget_bytes(256 * 1024)
        .build();
    let mut ctx_t1 = eng_t1.create_context().unwrap();
    // G2: 0 B en reposo antes de la primera grabación de IC (contadores opt-in).
    assert_eq!(ctx_t1.tier1_stats().ic_table_bytes, 0);
    ctx_t1.set_tier1_counters_enabled(true);

    let src = r#"
        var log = [];
        function getX(o) { return o.x; }
        function setX(o, v) { o.x = v; }
        function setM(o, v) { o.x = v; }
        function getP(o) { return o.p; }

        // Sitio monomórfico dedicado de escritura propia (SET_PROP).
        var mono = { x: 0 };
        for (var mk = 0; mk < 10; mk++) {
            setM(mono, mk);
        }

        // 1, 2, 4 y 8 receptores propios.
        var s8 = [
            { x: 1 },
            { a: 0, x: 2 },
            { b: 0, c: 0, x: 3 },
            { d: 0, e: 0, f: 0, x: 4 },
            { g: 0, h: 0, i: 0, j: 0, x: 5 },
            { k: 0, l: 0, m: 0, n: 0, o: 0, x: 6 },
            { q: 0, r: 0, s: 0, t: 0, u: 0, v: 0, x: 7 },
            { w: 0, y: 0, z: 0, aa: 0, ab: 0, ac: 0, ad: 0, x: 8 }
        ];
        var sum = 0;
        for (var k = 0; k < 20; k++) {
            for (var i = 0; i < s8.length; i++) {
                setX(s8[i], getX(s8[i]) + 1);
                sum += getX(s8[i]);
            }
        }

        // 4 receptores heredados.
        var proto = { p: 10 };
        var p1 = Object.create(proto); p1.a = 1;
        var p2 = Object.create(proto); p2.b = 2;
        var p3 = Object.create(proto); p3.c = 3;
        var p4 = Object.create(proto); p4.d = 4;
        var psum = 0;
        for (var j = 0; j < 20; j++) {
            psum += getP(p1) + getP(p2) + getP(p3) + getP(p4);
        }

        // Getter observable: una guarda fallida no debe repetir la lectura.
        var reads = 0;
        var getterObj = {};
        Object.defineProperty(getterObj, "x", {
            get: function() { reads++; return 77; },
            enumerable: true,
            configurable: true
        });
        var gv = getX(getterObj);

        // Proxy y cambio de forma en callback.
        var proxy = new Proxy({ x: 9 }, {
            get: function(t, prop) { log.push("pg:" + prop); return t[prop]; }
        });
        var pv = getX(proxy);
        var holder = { x: 1 };
        Object.defineProperty(holder, "t", {
            get: function() { holder.extra = 42; return 5; },
            configurable: true
        });
        var tv = holder.t + holder.x;

        // Mezcla propio + heredado + read-only + delete.
        var ro = {};
        Object.defineProperty(ro, "x", { value: 3, writable: false, configurable: true });
        setX(ro, 99);
        var mix = getX(p1) + getX({ x: 2 });
        delete p1.a;
        for (var i = 0; i < s8.length; i++) { sum += getX(s8[i]); }

        JSON.stringify([sum, psum, reads, gv, pv, tv, ro.x, mix, log.join(",")]);
    "#;

    let out_t1 = eng_t1.eval_in(&mut ctx_t1, src).unwrap();
    let st = ctx_t1.tier1_stats();
    assert!(st.ic_table_bytes > 0 && st.ic_table_bytes <= 256 * 1024);
    assert!(st.get_hits > 0, "expected get_hits > 0, got {st:?}");
    assert!(st.set_hits > 0, "expected set_hits > 0, got {st:?}");
    assert!(st.proto_hits > 0, "expected proto_hits > 0, got {st:?}");
    assert!(
        st.megamorphic_sites > 0,
        "expected megamorphic_sites > 0, got {st:?}"
    );
    let b_t1 = ctx_t1.last_budget_left;

    let eng_t0 = Engine::builder()
        .instruction_budget(500_000)
        .execution_tier(ExecutionTier::T0)
        .build();
    let mut ctx_t0 = eng_t0.create_context().unwrap();
    let out_t0 = eng_t0.eval_in(&mut ctx_t0, src).unwrap();
    let b_t0 = ctx_t0.last_budget_left;

    let s_t1 = ctx_t1.format_value(out_t1);
    let s_t0 = ctx_t0.format_value(out_t0);
    assert_eq!(s_t1, s_t0);
    assert_eq!(b_t1, b_t0, "presupuesto divergente T1 vs T0");
    assert!(s_t1.contains(",1,77,9,6,3,"));
    let _ = ctx_t1.collect_garbage();
    let _ = ctx_t0.collect_garbage();

    // Con contadores desactivados (por defecto), las ICs siguen activas y en 0 B al inicio.
    let mut ctx_default = eng_t1.create_context().unwrap();
    assert_eq!(ctx_default.tier1_stats().ic_table_bytes, 0);
    let out_def = eng_t1.eval_in(&mut ctx_default, src).unwrap();
    let st_def = ctx_default.tier1_stats();
    assert!(st_def.ic_table_bytes > 0 && st_def.ic_table_bytes <= 256 * 1024);
    assert_eq!(st_def.get_hits, 0);
    assert_eq!(st_def.set_hits, 0);
    assert_eq!(st_def.proto_hits, 0);
    assert_eq!(ctx_default.format_value(out_def), s_t0);
}

#[test]
fn overflow_slot_transition_ic_and_invalidation() {
    let src = r#"
        function fill(o, v) {
            o.p0 = v; o.p1 = v + 1; o.p2 = v + 2; o.p3 = v + 3;
            o.p4 = v + 4; o.p5 = v + 5; o.p6 = v + 6; o.p7 = v + 7;
            o.p8 = v + 8; o.p9 = v + 9; o.p10 = v + 10; o.p11 = v + 11;
        }
        var sum = 0;
        var last = null;
        for (var i = 0; i < 100; i++) {
            var o = {};
            fill(o, i);
            sum += o.p0 + o.p4 + o.p11;
            last = o;
        }
        var keys = Object.keys(last).join(",");
        // No extensible tras calentar IC de transición en overflow.
        var ne = { p0: 0, p1: 1, p2: 2, p3: 3, p4: 4 };
        Object.preventExtensions(ne);
        var neErr = "";
        try { fill(ne, 7); } catch (e) { neErr = e.name; }
        // Setter en prototipo invalida transición IC vía proto_epoch.
        var setterHits = 0;
        var pr = {};
        Object.defineProperty(pr, "p9", { set: function(v) { setterHits += v; }, configurable: true });
        var child = Object.create(pr);
        fill(child, 2);
        [sum, keys, ne.p5 === undefined, setterHits, neErr === "" || neErr === "TypeError"].join("|");
    "#;

    let eng_t0 = Engine::builder()
        .instruction_budget(500_000)
        .execution_tier(ExecutionTier::T0)
        .build();
    let eng_t1 = Engine::builder()
        .instruction_budget(500_000)
        .execution_tier(ExecutionTier::T1)
        .build();
    let mut ctx_t0 = eng_t0.create_context().unwrap();
    let mut ctx_t1 = eng_t1.create_context().unwrap();
    ctx_t1.set_tier1_counters_enabled(true);
    let out_t0 = eng_t0.eval_in(&mut ctx_t0, src).unwrap();
    let out_t1 = eng_t1.eval_in(&mut ctx_t1, src).unwrap();
    assert_eq!(ctx_t1.format_value(out_t1), ctx_t0.format_value(out_t0));
    assert_eq!(ctx_t1.last_budget_left, ctx_t0.last_budget_left);
    assert!(ctx_t1.format_value(out_t1).ends_with("|true|11|true"));
    let st = ctx_t1.tier1_stats();
    assert!(
        st.set_hits > 500,
        "se esperaban aciertos de transición en overflow: {st:?}"
    );

    // OOM al crecer overflow durante transición IC no corrompe el objeto ni la VM.
    let oom_eng = Engine::builder()
        .instruction_budget(500_000)
        .heap_limit(128 * 1024)
        .execution_tier(ExecutionTier::T1)
        .build();
    let mut oom_ctx = oom_eng.create_context().unwrap();
    let oom_src = r#"
        function grow(o) {
            o.a = 1; o.b = 2; o.c = 3; o.d = 4;
            o.e = 5; o.f = 6; o.g = 7; o.h = 8;
            o.i = 9; o.j = 10; o.k = 11; o.l = 12;
        }
        var keep = [];
        for (var i = 0; i < 4000; i++) {
            var x = {};
            grow(x);
            keep.push(x);
        }
    "#;
    let err = oom_eng.eval_in(&mut oom_ctx, oom_src);
    assert!(err.is_err(), "se esperaba OOM controlado");
}
