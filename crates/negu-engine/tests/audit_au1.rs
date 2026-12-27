#![cfg(feature = "compiler")]

use negu_engine::{Engine, Error, ExecutionTier, Value};

fn eval_tier(tier: ExecutionTier, src: &str) -> Result<String, Error> {
    let engine = Engine::builder()
        .instruction_budget(5_000_000)
        .execution_tier(tier)
        .build();
    let mut ctx = engine.create_context()?;
    let out = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let out_c = std::rc::Rc::clone(&out);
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
    )?;
    let _ = engine.eval_in(&mut ctx, src)?;
    Ok(out.borrow().join("\n"))
}

#[test]
fn au1_array_length_truncate_grow_readonly_and_gc() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let src = r#"
            var a = [1, 2, 3];
            a.length = 0;
            print(a.length, 0 in a, 1 in a, 2 in a, a[0]);
            a.length = 2;
            print(a.length, 0 in a, a[0]);

            // Sparse array truncation
            var sp = [];
            sp[2000] = 77;
            sp[5] = 11;
            sp.length = 10;
            print(sp.length, 5 in sp, 2000 in sp);
            sp.length = 3000;
            print(sp.length, 2000 in sp);

            // Computed key "length"
            var c = [10, 20, 30];
            var k = "len" + "gth";
            c[k] = 1;
            print(c.length, 1 in c);

            // Warm IC loop over plain object then array.length
            function setLen(o, v) { o.length = v; }
            var plain = { length: 1 };
            for (var i = 0; i < 5; i++) setLen(plain, i);
            var arr = [1, 2, 3, 4];
            setLen(arr, 1);
            print(arr.length, 1 in arr, 3 in arr);

            // Invalid length throws RangeError
            var bad = 0;
            for (var v of [-1, NaN, Infinity, 1.5, 4294967296]) {
                try { var x = [1]; x.length = v; } catch (e) { if (e.name === "RangeError") bad++; }
            }
            print(bad);

            // Non-configurable element stops truncation
            var nc = [1, 2, 3, 4];
            Object.defineProperty(nc, "2", { value: 99, configurable: false });
            nc.length = 0;
            print(nc.length, nc[2], 3 in nc);
            var strictErr = false;
            try { "use strict"; (function() { "use strict"; nc.length = 0; })(); } catch (e) { strictErr = e.name === "TypeError"; }
            print(strictErr);

            // Non-writable length rejects change
            var ro = [1, 2, 3];
            Object.defineProperty(ro, "length", { writable: false });
            ro.length = 0;
            print(ro.length, Object.getOwnPropertyDescriptor(ro, "length").writable);
            var roStrict = false;
            try { (function() { "use strict"; ro.length = 1; })(); } catch (e) { roStrict = e.name === "TypeError"; }
            print(roStrict);
            var roGrow = false;
            try { (function() { "use strict"; ro[5] = 9; })(); } catch (e) { roGrow = e.name === "TypeError"; }
            print(ro.length, roGrow);
        "#;
        let out = eval_tier(tier, src).expect("au1_array_length");
        assert_eq!(
            out,
            [
                "0 false false false undefined",
                "2 false undefined",
                "10 true false",
                "3000 false",
                "1 false",
                "1 false false",
                "5",
                "3 99 false",
                "true",
                "3 false",
                "true",
                "3 true",
            ]
            .join("\n"),
            "tier={tier:?}"
        );
    }

    // Verify GC reclaims objects dropped by array truncation
    let engine = Engine::builder().instruction_budget(5_000_000).build();
    let mut ctx = engine.create_context().unwrap();
    engine
        .eval_in(
            &mut ctx,
            "var hold = []; for (var i = 0; i < 200; i++) hold.push({ x: i, y: i + 1 });",
        )
        .unwrap();
    ctx.collect_garbage();
    let before = ctx.heap_diagnostics().live_objects;
    engine.eval_in(&mut ctx, "hold.length = 0;").unwrap();
    ctx.collect_garbage();
    let after = ctx.heap_diagnostics().live_objects;
    assert!(
        after + 150 <= before,
        "expected GC to reclaim truncated array elements: before={before} after={after}"
    );
}

#[test]
fn au1_global_resolution_reference_error_and_typeof() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let src = r#"
            var called = false;
            function spy(x) { called = true; return x; }
            var errName = "";
            try { spy(noExiste); } catch (e) { errName = e.name; }
            print(errName, called);

            // Declared global with undefined value must NOT throw
            var esUndef = undefined;
            print(esUndef);

            // typeof on undeclared returns "undefined"
            print(typeof noExiste);

            // TDZ throws ReferenceError even under typeof
            var tdzErr = "";
            try { (function() { return typeof t; let t = 1; })(); } catch (e) { tdzErr = e.name; }
            print(tdzErr);

            // Deleting a declared global invalidates IC and subsequently throws ReferenceError
            function readX() { return globalTemp; }
            globalThis.globalTemp = 42;
            print(readX(), readX());
            delete globalThis.globalTemp;
            var delErr = "";
            try { readX(); } catch (e) { delErr = e.name; }
            print(delErr);
        "#;
        let out = eval_tier(tier, src).expect("au1_globals");
        assert_eq!(
            out,
            [
                "ReferenceError false",
                "undefined",
                "undefined",
                "ReferenceError",
                "42 42",
                "ReferenceError",
            ]
            .join("\n"),
            "tier={tier:?}"
        );
    }
}

#[test]
fn au1_array_from_set_iterables_close_and_gc() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let src = r#"
            var s = Array.from(new Set([1, 2, 2]));
            print(s.length, s[0], s[1]);

            var m = Array.from(new Map([["a", 1], ["b", 2]]));
            print(m.length, m[0][0], m[0][1], m[1][0], m[1][1]);

            // Iterator protocol methods return real iterators
            var sit = new Set([10, 20]).values();
            print(sit[Symbol.iterator]() === sit, sit.next().value, sit.next().value, sit.next().done);
            var mit = new Map([["k", 9]]).entries();
            print(mit[Symbol.iterator]() === mit, mit.next().value.join("="), mit.next().done);

            // Iterable protocol takes precedence over contradictory length
            var custom = {
                length: 99,
                0: "bad",
                [Symbol.iterator]: function() {
                    var i = 0;
                    return {
                        next: function() {
                            return i < 3 ? { value: i++ * 10, done: false } : { value: undefined, done: true };
                        }
                    };
                }
            };
            print(Array.from(custom).join(","));

            // Array-like fallback when no Symbol.iterator
            print(Array.from({ length: 3, 0: "a", 2: "c" }).join(","));

            // mapFn throwing closes iterator
            var closed = false;
            var closable = {
                [Symbol.iterator]: function() {
                    var i = 0;
                    return {
                        next: function() { return { value: ++i, done: i > 5 }; },
                        return: function() { closed = true; return { done: true }; }
                    };
                }
            };
            var threw = "";
            try {
                Array.from(closable, function(v) { if (v === 2) throw new Error("boom"); return v; });
            } catch (e) { threw = e.message; }
            print(threw, closed);

            // Unicode string iteration via Array.from
            var u = Array.from("A\uD83D\uDE00B");
            print(u.length, u[0], u[1].length, u[2]);
        "#;
        let out = eval_tier(tier, src).expect("au1_array_from");
        assert_eq!(
            out,
            [
                "2 1 2",
                "2 a 1 b 2",
                "true 10 20 true",
                "true k=9 true",
                "0,10,20",
                "a,,c",
                "boom true",
                "3 A 2 B",
            ]
            .join("\n"),
            "tier={tier:?}"
        );
    }

    // GC during mapFn callback must not corrupt elements
    let engine = Engine::builder().instruction_budget(5_000_000).build();
    let mut ctx = engine.create_context().unwrap();
    let out = engine
        .eval_in(
            &mut ctx,
            r#"
                var s = new Set([{v:1},{v:2},{v:3}]);
                var res = Array.from(s, function(item, i) {
                    var trash = [];
                    for (var j = 0; j < 200; j++) trash.push({ j: j });
                    return item.v + ":" + i;
                });
                res.join(",");
            "#,
        )
        .unwrap();
    assert_eq!(ctx.format_value(out), "1:0,2:1,3:2");
}
