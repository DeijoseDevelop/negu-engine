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

#[test]
fn live_ordered_collections() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let src = r#"
            const s = new Set([1,2,3,4]);
            for (const x of s) s.delete(x);
            print(s.size);
            const m = new Map([[1,1],[2,2],[3,3]]);
            for (const k of m.keys()) m.delete(k);
            print(m.size);
            s.add(1).add(2);
            const i = s.values();
            print(i.next().value);
            s.clear(); s.add(3);
            print(i.next().value, i.next().done);
            s.add(4);
            print(i.next().done);
            s.forEach(x => { print(x); if (x === 3) { s.delete(4); s.add(5); } });
            m.set(1,1).set(2,2);
            m.forEach((v,k) => { print(k,v); if (k === 1) m.set(2,7).set(3,8); });
            const o = {};
            m.clear();
            m.set(-0,1).set(NaN,2).set('ab',3).set(42n,4).set(o,5);
            print(m.size,m.get(0),m.get(0/0),m.get('a'+'b'),m.get(41n+1n),m.get(o),m.has({}));
        "#;
        assert_eq!(
            eval_tier(tier, src).unwrap(),
            "0\n0\n1\n3 true\ntrue\n3\n5\n1 1\n2 7\n3 8\n5 1 2 3 4 5 false"
        );
    }
}

#[test]
fn object_group_by_iterates_and_closes() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let src = r#"
            const tag = Symbol();
            const g = Object.groupBy(new Set([3,4,5]), (x,i) => i === 1 ? tag : "__proto__");
            print(Object.getPrototypeOf(g) === null,g.__proto__.join(','),g[tag][0]);
            const xs = [1,2];
            print(Object.groupBy(xs, (x,i) => { if (!i) xs.push(3); return x%2; })[1].join(','));
            function* items(){ try { yield 1; } finally { print('closed'); } }
            try { Object.groupBy(items(), () => { throw 42; }); } catch(e) { print(e); }
            try { Object.groupBy([], 1); } catch(e) { print(e.name); }
        "#;
        assert_eq!(
            eval_tier(tier, src).unwrap(),
            "true 3,5 4\n1,3\nclosed\n42\nTypeError"
        );
    }
}

#[test]
fn map_group_by_and_live_cursors_after_churn() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let src = r#"
            const key = {};
            const m = Map.groupBy([1,2,3,4], (v,i) => i%2 ? key : NaN);
            print(m.size,m.get(key).join(','),m.get(NaN).join(','));
            const s = new Set();
            for(let i=0;i<1000;++i) s.add(i);
            let it = s.keys();
            print(it.next().value);
            for(let i=1;i<990;++i) s.delete(i);
            for(let i=0;i<1000;++i) s.add(i);
            print(it.next().value,s.size,s.has(999),s.has(1000));
            const a = new Set([1,2,3]), b = new Set([2,3,4]);
            print(Array.from(a.union(b)).join(','),Array.from(a.symmetricDifference(b)).join(','));
            const other = new Map();
            other.set(0,undefined).set(1,42);
            print(other.has(0),other.has(-0),other.delete(2),other.delete(1),other.size);
            other.get = function(){return 'custom';};
            print(other.get(0));
        "#;
        assert_eq!(
            eval_tier(tier, src).unwrap(),
            "2 2,4 1,3\n0\n990 1000 true false\n1,2,3,4 1,4\ntrue true false true 1\ncustom"
        );
    }
}

#[test]
fn ordered_collection_mutation_and_iterator_close() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let src = r#"
            const m = new Map();
            let first = m.entries();
            for (let i = 0; i < 128; ++i) m.set('k' + i, i);
            print(first.next().value.join(':'));
            for (let i = 0; i < 100; ++i) m.delete('k' + i);
            for (let i = 0; i < 100; ++i) m.set('k' + i, 1000+i);
            print(first.next().value.join(':'),m.get('k0'),m.get('k99'),m.size);
            const sym = Symbol();
            m.set(sym, 3).set(1.5,4).set(-1,5).set(1n,6);
            print(m.get(sym),m.get(3/2),m.get(-1),m.get(BigInt(1)));
            let seen = 0;
            class Limited extends Set {
                add(x){ if (++seen === 2) throw x; return super.add(x); }
            }
            function* input(){
                try { yield 1; yield 2; yield 3; }
                finally { print('closed'); }
            }
            try { new Limited(input()); } catch(e) { print(e,seen); }
            const gen = (function*(){
                try { yield 1; } finally { yield 2; }
                print('unreachable');
            })();
            try { Map.groupBy(gen, () => { throw 3; }); } catch(e) { print(e); }
            print(gen.next().done);
        "#;
        assert_eq!(
            eval_tier(tier, src).unwrap(),
            "k0:0\nk100:100 1000 1099 128\n3 4 5 6\nclosed\n2 2\n3\ntrue"
        );
    }
}
