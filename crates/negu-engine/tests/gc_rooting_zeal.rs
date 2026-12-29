#![cfg(feature = "compiler")]
use negu_engine::Engine;

fn eval_with_zeal(src: &str, zeal: u32) -> (String, u64) {
    let engine = Engine::new(50_000_000);
    let mut ctx = engine.create_context().expect("context");
    ctx.set_random(alloc::rc::Rc::new(|| 0.5));
    let mut printed = String::new();
    let buf = alloc::rc::Rc::new(core::cell::RefCell::new(Vec::<String>::new()));
    let buf_cb = alloc::rc::Rc::clone(&buf);
    ctx.register_native(
        "print",
        0,
        alloc::rc::Rc::new(move |c, _this, args| {
            let parts: Vec<String> = args.iter().map(|&v| c.format_value(v)).collect();
            buf_cb.borrow_mut().push(parts.join(" "));
            Ok(negu_engine::Value::UNDEFINED)
        }),
    )
    .expect("register print");
    let before = ctx.heap_diagnostics().total_collections;
    ctx.heap.set_gc_zeal(zeal);
    engine.eval_in(&mut ctx, src).unwrap_or_else(|e| {
        panic!(
            "eval failed under gc_zeal={zeal}: {e:?}\nprinted:\n{:?}\nsrc:\n{src}",
            buf.borrow()
        )
    });
    engine
        .poll_jobs(&mut ctx, 10_000)
        .unwrap_or_else(|e| panic!("poll_jobs failed under gc_zeal={zeal}: {e:?}\nsrc:\n{src}"));
    let after = ctx.heap_diagnostics().total_collections;
    for line in buf.borrow().iter() {
        printed.push_str(line);
        printed.push('\n');
    }
    (printed, after - before)
}

extern crate alloc;

fn assert_zeal_matches(name: &str, src: &str, zeal: u32) {
    let (expected, _) = eval_with_zeal(src, 0);
    let (actual, cycles) = eval_with_zeal(src, zeal);
    assert_eq!(
        actual, expected,
        "mismatch in {name} under gc_zeal={zeal} (cycles={cycles})"
    );
    assert!(
        cycles > 0,
        "expected GC cycles in {name} under gc_zeal={zeal}"
    );
}

#[test]
fn array_methods_and_from_survive_gc_zeal_1() {
    assert_zeal_matches(
        "array_methods",
        r#"
        var a = [1, 2, 3, 4, 5, 6];
        var m = a.map(function(x) { return { v: x, s: 'k_' + x }; });
        var f = m.filter(function(o) { return o.v % 2 === 0; });
        var fm = a.flatMap(function(x) { return [x, x * 10]; });
        var red = a.reduce(function(acc, x) { return acc + x; }, 0);
        var redr = a.reduceRight(function(acc, x) { return acc + '-' + x; }, '');
        var srt = [{v:3},{v:1},{v:2}].sort(function(x, y) { return x.v - y.v; });
        var ts = [3,1,2].toSorted();
        var tr = [1,2,3].toReversed();
        var tsp = [1,2,3,4].toSpliced(1, 2, 9);
        var w = [1,2,3].with(1, 42);
        var sl = m.slice(1, 4);
        var cc = a.concat([{v:7}], [8, 9]);
        var sp = [1,2,3,4].splice(1, 2, 8);
        var fl = [[1,[2]], [3]].flat(2);
        var jn = [1, {toString: function(){ return 'x'; }}, 3].join(':');
        var cm = Array.prototype.map.call('abcd', function(c, i) { return c + i; });
        var fr1 = Array.from([1,2,3,4], function(x) { return { w: x * 2 }; });
        var fr2 = Array.from('xyz', function(c) { return c + '!'; });
        var fr3 = Array.from({0:'a', 1:'b', length: 2}, function(x) { return x.toUpperCase(); });
        print(m.length, m[5].s, f.length, f[2].v, fm.length, fm[11]);
        print(red, redr, srt[0].v, ts.join(','), tr.join(','), tsp.join(','), w.join(','));
        print(sl.length, cc.length, sp.join(','), fl.join(','), jn, cm.join(','));
        print(fr1.length, fr1[3].w, fr2.join(','), fr3.join(','));
        "#,
        1,
    );
}

#[test]
fn closures_and_upvalues_survive_gc_zeal_1() {
    assert_zeal_matches(
        "closures",
        r#"
        var fns = [];
        for (let i = 0; i < 12; i++) {
            var label = 'fn_' + i;
            fns.push(function named() { return label + ':' + i; });
        }
        print(fns.length, fns[0].name, fns[0](), fns[11]());
        "#,
        1,
    );
}

#[test]
fn object_and_json_survive_gc_zeal_1() {
    assert_zeal_matches(
        "object_json",
        r#"
        var src = { a: { x: 1 }, b: 'hello', 0: 'zero', 2: 'two' };
        var k = Object.keys(src);
        var v = Object.values(src);
        var e = Object.entries(src);
        var fe = Object.fromEntries(e);
        var asn = Object.assign({ z: 9 }, src);
        var cr = Object.create(src, { p: { value: { q: 7 }, enumerable: true } });
        var dp = Object.defineProperties({}, { r: { value: 'ok', enumerable: true } });
        var d1 = Object.getOwnPropertyDescriptor(cr, 'p');
        var d2 = Object.getOwnPropertyDescriptors(cr);
        var gn = Object.getOwnPropertyNames(cr);
        var sym = Symbol('s');
        var so = {}; so[sym] = 123;
        var gs = Object.getOwnPropertySymbols(so);
        var parsed = JSON.parse('{"a":[1,{"b":"hi"},[true,false,null]],"c":{"d":42}}');
        var revived = JSON.parse('{"x":1,"y":{"z":2}}', function(k, v) { return typeof v === 'number' ? v * 10 : v; });
        var str = JSON.stringify({ g: 1, get h() { return { n: 2 }; } }, function(k, v) { return v; });
        print(k.join(','), v.length, e.length, fe.b, asn.a.x, cr.p.q, dp.r);
        print(d1.value.q, d2.p.enumerable, gn.join(','), gs.length);
        print(parsed.a[1].b, parsed.c.d, revived.x, revived.y.z, str);
        "#,
        1,
    );
}

#[test]
fn strings_maps_sets_typed_arrays_regexp_survive_gc_zeal_1() {
    assert_zeal_matches(
        "modern_stdlib",
        r#"
        print('a,b,c,d'.split(',').join('|'));
        print('foo123bar456'.replace(/(\d+)/g, function(m) { return '[' + m + ']'; }));
        print('ab12ab34'.match(/ab/g).join(','));
        print([...('ab12ab34'.matchAll(/(a)(b)/g))].map(function(x) { return x[0]; }).join(','));
        print('7'.padStart(4, '0'), '7'.padEnd(4, '_'));
        var m = new Map([['a', {v:1}], ['b', {v:2}], ['c', {v:3}]]);
        var me = [...m.entries()];
        var mk = [...m.keys()];
        var mv = [...m.values()];
        var s = new Set([{x:1}, {x:2}, 'hello']);
        print(me.length, me[2][0], me[2][1].v, mk.join(','), mv.length, s.size, [...s.values()].length);
        var ta = Int32Array.from([1, 2, 3, 4], function(x) { return x * 3; });
        var ta2 = Int32Array.of(9, 8, 7);
        var tm = ta.map(function(x) { return x + 1; });
        var tf = ta.filter(function(x) { return x > 3; });
        var ts = ta.slice(1, 3);
        var sub = ta.subarray(1, 3);
        var dv = new DataView(ta.buffer);
        print(ta.length, ta2[0], tm[3], tf.length, ts[0], sub[1], dv.getInt32(0, true));
        var re = /(?<word>[a-z]+)-(?<num>\d+)/d;
        var rx = re.exec('abc-123');
        print(rx[0], rx.groups.word, rx.groups.num, rx.indices[1][0], rx.indices[1][1]);
        "#,
        1,
    );
}

#[test]
fn promises_classes_proxy_errors_generators_survive_gc_zeal_1() {
    assert_zeal_matches(
        "async_classes_proxy",
        r#"
        class Base {
            field = { k: 'base' };
            #secret = 41;
            getSecret() { return this.#secret; }
        }
        class Sub extends Base {
            extra = 'sub_' + 1;
            compute() { return this.field.k + ':' + this.extra + ':' + (this.getSecret() + 1); }
        }
        var inst = new Sub();
        print(inst.compute());
        var pr = Proxy.revocable({ a: 1 }, { get: function(t, p) { return t[p] + 10; } });
        print(pr.proxy.a);
        pr.revoke();
        var err = new TypeError('boom', { cause: { code: 7 } });
        print(err.name, err.message, err.cause.code, typeof err.stack);
        function* gen() { yield { y: 1 }; yield { y: 2 }; }
        var g = gen();
        print(g.next().value.y, g.next().value.y, g.next().done);
        async function af() { var v = await Promise.resolve({ ok: 9 }); return v.ok; }
        af().then(function(r) { print('async', r); });
        Promise.all([Promise.resolve(1), Promise.resolve({v:2})]).then(function(a) { print('all', a[0], a[1].v); });
        Promise.allSettled([Promise.resolve('y'), Promise.reject('n')]).then(function(a) { print('allS', a[0].status, a[1].status); });
        Promise.any([Promise.reject(1), Promise.resolve('win')]).then(function(v) { print('any', v); });
        Promise.race([Promise.resolve('fast'), Promise.resolve('slow')]).then(function(v) { print('race', v); });
        function showArgs() { return [...arguments].join('-'); }
        print(showArgs('x', 'y', 'z'));
        var o1 = { a: 1, b: { c: 2 } };
        var o2 = { ...o1, d: 3 };
        print(o2.b.c, o2.d);
        "#,
        1,
    );
}

#[test]
fn differential_corpus_matches_under_gc_zeal_5() {
    let corpus = std::fs::read_to_string("../../tests/differential/corpus.js")
        .expect("read differential corpus");
    assert_zeal_matches("differential_corpus", &corpus, 5);
}

struct MemoryLoader {
    modules: std::collections::BTreeMap<String, String>,
}

impl negu_engine::ModuleLoader for MemoryLoader {
    fn resolve(
        &mut self,
        specifier: &str,
        _referrer: Option<&str>,
    ) -> Result<String, negu_engine::Error> {
        Ok(specifier.to_string())
    }
    fn load(&mut self, resolved_id: &str) -> Result<String, negu_engine::Error> {
        self.modules
            .get(resolved_id)
            .cloned()
            .ok_or_else(|| negu_engine::Error::SyntaxError(format!("missing module {resolved_id}")))
    }
}

#[test]
fn module_exports_survive_explicit_gc() {
    let engine = Engine::new(50_000_000);
    let mut ctx = engine.create_context().expect("context");
    ctx.set_random(alloc::rc::Rc::new(|| 0.5));
    let mut loader = MemoryLoader {
        modules: std::collections::BTreeMap::new(),
    };
    loader.modules.insert(
        "mod_a.mjs".into(),
        "export const payload = { answer: 42, nested: { ok: true } };".into(),
    );
    loader.modules.insert(
        "mod_b.mjs".into(),
        "import { payload } from 'mod_a.mjs'; payload.answer + ':' + payload.nested.ok;".into(),
    );
    engine
        .eval_module(&mut ctx, "mod_a.mjs", &mut loader)
        .expect("load mod_a");
    let _ = ctx.collect_garbage();
    let _ = ctx.collect_garbage();
    let val = engine
        .eval_module(&mut ctx, "mod_b.mjs", &mut loader)
        .expect("load mod_b");
    assert_eq!(ctx.format_value(val), "42:true");
}

#[test]
fn reflect_regexp_and_map_ctor_survive_gc_zeal_1() {
    assert_zeal_matches(
        "reflect_regexp_map",
        r#"
        var sym = Symbol('rk');
        var o = { b: 2, 0: 'zero', a: 1 };
        o[sym] = 9;
        var rk = Reflect.ownKeys(o);
        var rd = Reflect.getOwnPropertyDescriptor(o, 'a');
        var re = new RegExp('(?<k>[a-z]+)=(\\d+)', 'gd');
        var m = re.exec('foo=12 bar=34');
        var mp = new Map([['x', { v: 1 }], ['y', { v: 2 }]]);
        print(rk.length, rd.value, m[0], m.groups.k, mp.get('y').v);
        "#,
        1,
    );
}

#[cfg(feature = "intl")]
#[test]
fn intl_survives_gc_zeal_1() {
    assert_zeal_matches(
        "intl",
        r#"
        var locs = Intl.getCanonicalLocales(['en-us', 'es-co']);
        var loc = new Intl.Locale('es-latn-co');
        var nf = new Intl.NumberFormat('en-US', { style: 'currency', currency: 'USD' });
        var col = new Intl.Collator('en-US', { sensitivity: 'base' });
        var pr = new Intl.PluralRules('en-US', { type: 'ordinal' });
        print(locs.join(','), loc.language, loc.region, nf.format(12.5), col.compare('a', 'A'), pr.select(2));
        print(nf.resolvedOptions().locale);
        "#,
        1,
    );
}

#[test]
fn phase_b_new_paths_survive_gc_zeal_1() {
    assert_zeal_matches(
        "phase_b",
        r#"
        var s1 = new Set([{ a: 1 }, { a: 2 }, 3, 4]);
        var s2 = new Set([3, 4, { b: 5 }]);
        var like = { size: 2, has: function(x) { return x === 3 || x === 5; }, keys: function*() { yield 3; yield 5; } };
        print(s1.union(s2).size, s1.intersection(s2).size, s1.difference(s2).size, s1.symmetricDifference(s2).size);
        print(s1.isSubsetOf(s2), s1.isSupersetOf(new Set([3])), s1.isDisjointFrom(new Set([9])), s1.intersection(like).size);
        var [x, y, ...rest] = (function*() { yield { v: 1 }; yield { v: 2 }; yield { v: 3 }; yield { v: 4 }; })();
        print(x.v, y.v, rest.length, rest[1].v);
        var bi = 10n;
        print((bi++).toString(), (++bi).toString(), (--bi).toString(), (bi--).toString(), bi.toString());
        var af = Array.from(new Set([{ k: 1 }, { k: 2 }]), function(o) { return o.k + this.off; }, { off: 10 });
        var sp = { 0: { z: 7 }, 1: { z: 8 }, length: 2, [Symbol.isConcatSpreadable]: true };
        var cc = [{ z: 6 }].concat(sp);
        print(af.join(','), cc.length, cc[2].z);
        var ta = new Int32Array([1, 2, 3, 4, 5]);
        ta.set(ta.subarray(0, 3), 1);
        var ts = ta.slice(1, 4);
        print(ta.join(','), ts.join(','), ta.fill(9, 2, 4).join(','));
        var re = /(?<k>[a-z]+)(\d+)/g;
        print('a1b2'.replace(re, function(m, p1, p2) { return p1 + ':' + p2 + ';'; }));
        print('a1b2'.match(re).join(','), 'zzb2'.search(re), 'x1y2z'.split(/\d/).join('|'));
        var prOut = [];
        Promise.all(new Set([Promise.resolve({ q: 1 }), { q: 2 }])).then(function(vs) { prOut.push(vs[0].q + ',' + vs[1].q); });
        Promise.allSettled([Promise.resolve(1), Promise.reject('e')]).then(function(vs) { prOut.push(vs.map(function(v) { return v.status; }).join(',')); });
        Promise.any([Promise.reject(1), Promise.resolve(99)]).then(function(v) { prOut.push(v); });
        print('ok');
        "#,
        1,
    );
}

#[test]
fn c3_callbacks_subclasses_proxy_async_iter_weak_and_exceptions_under_zeal_1() {
    let engine = Engine::new(50_000_000);
    let mut ctx = engine.create_context().expect("context");
    ctx.set_random(alloc::rc::Rc::new(|| 0.5));
    let log = alloc::rc::Rc::new(core::cell::RefCell::new(Vec::<String>::new()));
    let log_cb = alloc::rc::Rc::clone(&log);
    ctx.register_native(
        "hostBridge",
        2,
        alloc::rc::Rc::new(move |c, _this, args| {
            let cb = args[0];
            let payload = args[1];
            let res =
                negu_vm::call_function(c, cb, negu_engine::Value::UNDEFINED, &[payload], 100_000)?;
            let s = c.format_value(res);
            log_cb.borrow_mut().push(s);
            Ok(res)
        }),
    )
    .expect("hostBridge");
    ctx.heap.set_gc_zeal(1);
    let src = r#"
        class BaseArr extends Array {
            constructor(a, b) {
                super(a, b);
                this.tag = { nt: new.target.name };
            }
        }
        var ba = new BaseArr(10, 20);
        var hostRes = hostBridge(function(obj) {
            return { echoed: obj.v + ba[1] + ba.tag.nt.length };
        }, { v: 15 });

        var pTarget = { a: 5, b: 6 };
        var pLog = [];
        var proxy = new Proxy(pTarget, {
            get: function(t, k) { pLog.push('g:' + String(k)); return t[k] * 2; },
            set: function(t, k, v) { pLog.push('s:' + String(k)); t[k] = v; return true; },
            ownKeys: function(t) { return Object.keys(t); }
        });
        proxy.c = 7;
        var pSum = proxy.a + proxy.b + proxy.c;

        var customIter = {
            [Symbol.iterator]: function() {
                var i = 0;
                return {
                    next: function() {
                        if (i < 3) return { value: { n: ++i }, done: false };
                        return { value: undefined, done: true };
                    }
                };
            }
        };
        var itSum = 0;
        for (var item of customIter) itSum += item.n;

        var wm = new WeakMap();
        var ws = new WeakSet();
        var wr;
        var finCalled = [];
        var fr = new FinalizationRegistry(function(held) { finCalled.push(held); });
        (function() {
            var k1 = { alive: 1 };
            var k2 = { temp: 2 };
            wm.set(k1, k2);
            wm.set(k2, { chained: 99 });
            ws.add(k1);
            wr = new WeakRef({ gone: true });
            fr.register({ target: 1 }, 'finalized');
        })();

        var caught = '';
        try {
            try {
                throw new RangeError('inner', { cause: { id: 7 } });
            } catch (e) {
                caught = e.name + ':' + e.cause.id;
                throw new Error('outer');
            } finally {
                caught += ':fin';
            }
        } catch (e2) {
            caught += ':' + e2.message;
        }

        async function* agen() {
            yield await Promise.resolve({ a: 1 });
            yield await Promise.resolve({ a: 2 });
        }
        var agOut = 0;
        (async function() {
            for await (var x of agen()) {
                agOut += x.a;
            }
        })();
        JSON.stringify([hostRes.echoed, pSum, pLog.length, itSum, caught, wr.deref() === undefined]);
    "#;
    let val = engine.eval_in(&mut ctx, src).expect("eval");
    let val_str = ctx.format_value(val);
    let _ = engine.poll_jobs(&mut ctx, 10_000).expect("poll");
    let _ = ctx.collect_garbage();
    let _ = engine.poll_jobs(&mut ctx, 10_000).expect("poll finalizers");
    let ag = engine.eval_in(&mut ctx, "agOut;").expect("agOut");
    assert_eq!(ctx.format_value(ag), "3");
    assert_eq!(log.borrow().as_slice(), &["[object Object]"]);
    assert_eq!(val_str, r#"[42,36,4,6,"RangeError:7:fin:outer",true]"#);
    let fin_len = engine.eval_in(&mut ctx, "finCalled.length;").expect("fin");
    assert_eq!(fin_len.as_number(), Some(1.0));
}

#[test]
fn c3_interrupt_oom_and_drop_under_gc_zeal() {
    let engine = Engine::builder()
        .instruction_budget(50_000_000)
        .heap_limit(128 * 1024)
        .build();
    let mut ctx = engine.create_context().expect("context");
    ctx.heap.set_gc_zeal(2);
    // Cancelación explícita.
    ctx.interrupt_handle().request_interrupt();
    assert!(matches!(
        engine.eval_in(&mut ctx, "1 + 2;"),
        Err(negu_engine::Error::Interrupted)
    ));
    ctx.interrupt_handle().clear();
    // OOM limpio sin pánico bajo gc_zeal.
    let oom = engine.eval_in(
        &mut ctx,
        "var keep = []; for (var i = 0; i < 50000; i++) { keep.push({ a: i, b: 'x' + i }); }",
    );
    assert!(matches!(oom, Err(negu_engine::Error::OutOfMemory)));
    // Presión sostenida seguida de destrucción y verificación de estado.
    let ok = engine
        .eval_in(
            &mut ctx,
            "keep = null; var s = 0; for (var i = 0; i < 50; i++) s += i; s;",
        )
        .expect("recover after OOM");
    assert_eq!(ok.as_number(), Some(1225.0));
    drop(ctx);
}

#[test]
fn c3_tail_trim_reclaims_metadata_capacity_after_transient_peak() {
    let engine = Engine::new(50_000_000);
    let mut ctx = engine.create_context().expect("context");
    let before = ctx.heap_diagnostics();
    engine
        .eval_in(
            &mut ctx,
            "var tmp = []; for (var i = 0; i < 5000; i++) { tmp.push({ a: i }); } tmp = null;",
        )
        .expect("transient");
    let _ = ctx.collect_garbage();
    let after = ctx.heap_diagnostics();
    assert!(
        after.handle_capacity < before.handle_capacity + 256,
        "handle_capacity debió recortarse tras liberar la cola: before={}, after={}",
        before.handle_capacity,
        after.handle_capacity
    );
}

#[test]
fn live_collections_and_grouping_under_gc() {
    let src = r#"
        const m = new Map([[{}, {n:1}],[{}, {n:2}]]);
        m.forEach((v,k) => { m.delete(k); print([v].map(x=>x.n)[0]); });
        const g = Object.groupBy([{n:1},{n:2}], v => ({toString(){return 'key';}}));
        print(g.key[1].n);
        const items = { [Symbol.iterator]() { return {
            next(){ return {value:1,done:false}; },
            return(){ return {value:{}}; }
        }; }};
        try { Object.groupBy(items, () => {throw {message:'ok'};}); }
        catch (e) { print(e.message); }
    "#;
    assert_eq!(eval_with_zeal(src, 1).0, "1\n2\n2\nok\n");
}
