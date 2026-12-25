#![cfg(feature = "compiler")]

use negu_engine::{Engine, ExecutionTier};

fn eval_both_tiers(src: &str) -> String {
    let mut results = Vec::new();
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .instruction_budget(2_000_000)
            .execution_tier(tier)
            .build();
        let mut ctx = engine.create_context().unwrap();
        let v = engine.eval_in(&mut ctx, src).unwrap();
        let _ = engine.poll_jobs(&mut ctx, 1000).unwrap();
        let out = ctx.format_value(v);
        results.push(out);
    }
    assert_eq!(results[0], results[1], "divergencia entre T0 y T1");
    results.remove(0)
}

#[test]
fn eval_and_new_function_work_and_catch_errors() {
    let out = eval_both_tiers(
        r#"
        const n = eval("20 + 22");
        const same = eval(123);
        let syn = false;
        try { eval("function ( {"); } catch (e) { syn = e.name === "SyntaxError"; }
        let thrown = false;
        try { eval("throw new TypeError('boom')"); } catch (e) { thrown = e.name === "TypeError"; }
        const add = new Function("a", "b", "return a + b;");
        const mul = new Function("return 6 * 7;");
        JSON.stringify([n, same, syn, thrown, add(3, 4), mul()]);
        "#,
    );
    assert_eq!(out, r#"[42,123,true,true,7,42]"#);
}

#[test]
fn classes_support_private_fields_methods_accessors_static_and_brand_checks() {
    let out = eval_both_tiers(
        r#"
        class Counter {
            static #total = 0;
            static label = "ok";
            static {
                this.booted = true;
                this.#total = 10;
            }
            #count = 1;
            tag = "pub";
            constructor(start) {
                this.#count = start;
            }
            #double(x) { return x * 2; }
            get #scaled() { return this.#count * 10; }
            set #scaled(v) { this.#count = v / 10; }
            inc() {
                this.#count += 1;
                return this.#double(this.#count);
            }
            getVal() { return this.#scaled; }
            setVal(v) { this.#scaled = v; }
            hasPrivate(o) { return #count in o; }
            static getTotal() { return this.#total; }
        }
        class Foreign {
            get(c) { return c.getVal(); }
        }
        const c = new Counter(2);
        const incRes = c.inc();
        c.setVal(50);
        let badRecv = false;
        try {
            const read = c.hasPrivate({});
            badRecv = read === false;
        } catch (e) {
            badRecv = false;
        }
        let crossErr = false;
        try {
            const steal = Counter.prototype.getVal.call(new Foreign());
        } catch (e) {
            crossErr = e.name === "TypeError";
        }
        JSON.stringify([
            incRes,
            c.getVal(),
            c.tag,
            Counter.label,
            Counter.booted,
            Counter.getTotal(),
            c.hasPrivate(c),
            badRecv,
            crossErr,
            Object.keys(c),
            JSON.stringify(c)
        ]);
        "#,
    );
    assert_eq!(
        out,
        r#"[6,50,"pub","ok",true,10,true,true,true,["tag"],"{\"tag\":\"pub\"}"]"#
    );
}

#[test]
fn weak_ref_and_finalization_registry_respect_gc_and_poll_jobs() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .instruction_budget(2_000_000)
            .execution_tier(tier)
            .build();
        let mut ctx = engine.create_context().unwrap();
        engine
            .eval_in(
                &mut ctx,
                r#"
                var finalized = [];
                var reg = new FinalizationRegistry(function(held) {
                    finalized.push(held);
                });
                var token = {};
                var liveObj = { ok: 1 };
                var wrLive = new WeakRef(liveObj);
                var wrDead;
                (function() {
                    var dead = { bye: 1 };
                    wrDead = new WeakRef(dead);
                    reg.register(dead, "dead-1");
                    var cancelled = { no: 1 };
                    reg.register(cancelled, "never", token);
                    reg.unregister(token);
                })();
                var beforeDerefLive = wrLive.deref() === liveObj;
                "#,
            )
            .unwrap();
        // Antes de GC/poll_jobs no deben ejecutarse finalizadores.
        let before = engine.eval_in(&mut ctx, "finalized.length;").unwrap();
        assert_eq!(ctx.format_value(before), "0");

        let _ = ctx.collect_garbage();
        // Aún tras GC el finalizador espera explícitamente a `poll_jobs`.
        let after_gc_len = engine.eval_in(&mut ctx, "finalized.length;").unwrap();
        assert_eq!(ctx.format_value(after_gc_len), "0");

        let _ = engine.poll_jobs(&mut ctx, 100).unwrap();
        let summary = engine
            .eval_in(
                &mut ctx,
                r#"JSON.stringify([beforeDerefLive, wrLive.deref() === liveObj, wrDead.deref() === undefined, finalized]);"#,
            )
            .unwrap();
        assert_eq!(ctx.format_value(summary), r#"[true,true,true,["dead-1"]]"#);
    }
}

#[test]
fn shared_array_buffer_and_atomics_work() {
    let out = eval_both_tiers(
        r#"
        const sab = new SharedArrayBuffer(16);
        const i32 = new Int32Array(sab);
        const stored = Atomics.store(i32, 0, 10);
        const oldAdd = Atomics.add(i32, 0, 5);
        const oldSub = Atomics.sub(i32, 0, 3);
        const oldOr = Atomics.or(i32, 0, 16);
        const oldAnd = Atomics.and(i32, 0, 28);
        const oldXor = Atomics.xor(i32, 0, 4);
        const oldEx = Atomics.exchange(i32, 0, 99);
        const cxFail = Atomics.compareExchange(i32, 0, 1, 200);
        const cxOk = Atomics.compareExchange(i32, 0, 99, 123);
        const wNeq = Atomics.wait(i32, 0, 0, 10);
        const wTo = Atomics.wait(i32, 0, 123, 10);
        const notif = Atomics.notify(i32, 0, 1);
        const sliced = sab.slice(0, 4);
        JSON.stringify([
            sab.byteLength,
            sliced.byteLength,
            stored,
            oldAdd,
            oldSub,
            oldOr,
            oldAnd,
            oldXor,
            oldEx,
            cxFail,
            cxOk,
            Atomics.load(i32, 0),
            Atomics.isLockFree(4),
            Atomics.isLockFree(3),
            wNeq,
            wTo,
            notif
        ]);
        "#,
    );
    assert_eq!(
        out,
        r#"[16,4,10,10,15,12,28,28,24,99,99,123,true,false,"not-equal","timed-out",0]"#
    );
}

#[test]
fn async_generators_and_for_await_of_survive_gc() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .instruction_budget(2_000_000)
            .execution_tier(tier)
            .build();
        let mut ctx = engine.create_context().unwrap();
        engine
            .eval_in(
                &mut ctx,
                r#"
                var result = "";
                async function* gen() {
                    yield 1;
                    const x = await Promise.resolve(2);
                    yield x;
                    yield await Promise.resolve(3);
                }
                async function run() {
                    const out = [];
                    for await (const v of gen()) {
                        out.push(v);
                    }
                    const syncSum = [];
                    for await (const p of [Promise.resolve(10), 20]) {
                        syncSum.push(p);
                    }
                    result = JSON.stringify([out, syncSum]);
                }
                run();
                "#,
            )
            .unwrap();
        let _ = ctx.collect_garbage();
        let _ = engine.poll_jobs(&mut ctx, 1000).unwrap();
        let _ = ctx.collect_garbage();
        let _ = engine.poll_jobs(&mut ctx, 1000).unwrap();
        let v = engine.eval_in(&mut ctx, "result;").unwrap();
        assert_eq!(ctx.format_value(v), r#"[[1,2,3],[10,20]]"#);
    }
}

#[test]
fn extended_regexp_named_groups_lookbehind_unicode_indices_and_v_flag() {
    let out = eval_both_tiers(
        r#"
        const m1 = /(?<year>\d{4})-(?<month>\d{2})-(?<back>\k<month>)/d.exec("date 2026-12-12!");
        const m2 = /(?<=USD\s)\d+/.exec("EUR 10 USD 42");
        const m3 = /(?<!\$)\b\d+\b/.exec("$99 77");
        const m4 = /\p{Script=Latin}+/u.exec("123 café 456");
        const m5 = /\p{ASCII}/u.test("a");
        const m6 = /\P{ASCII}/u.test("é");
        const m7 = /[[a-c][x-z]]/v.test("y");
        let uvErr = false;
        try { new RegExp("a", "uv"); } catch (e) { uvErr = e.name === "SyntaxError"; }
        JSON.stringify([
            m1[0],
            m1.groups.year,
            m1.groups.month,
            m1.groups.back,
            m1.indices[0],
            m1.indices.groups.year,
            m2[0],
            m3[0],
            m4[0],
            m5,
            m6,
            m7,
            uvErr
        ]);
        "#,
    );
    assert_eq!(
        out,
        r#"["2026-12-12","2026","12","12",[5,15],[5,9],"42","77","café",true,true,true,true]"#
    );
}
