#![cfg(feature = "compiler")]

use negu_engine::{CompileOptions, Engine, ExecutionTier, Value, VmContext};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

fn inventory(label: &str, ctx: &VmContext) {
    let h = ctx.heap_diagnostics();
    println!(
        "{label} atoms={} shapes={} shape_storage={} shape_indirect={} handles={} indirect={} objects={} strings={} modules={}/{} roots={} jobs={}/{} ic={} live={} peak={}",
        ctx.atoms.len(),
        h.shapes_count,
        ctx.heap.shapes.storage_bytes(),
        ctx.heap.shapes.indirect_storage_bytes(),
        h.handle_capacity,
        h.indirect_storage_bytes,
        h.live_objects,
        h.live_strings,
        ctx.modules.len(),
        ctx.modules.capacity(),
        ctx.roots.len(),
        ctx.jobs.len(),
        ctx.jobs.capacity(),
        ctx.tier1.ic_table_bytes(),
        h.allocated_bytes,
        h.peak_bytes,
    );
}

fn bootstrap<const MODERN: bool>() {
    let mut heap = negu_gc::Heap::new(Default::default());
    let start = Instant::now();
    let mut atoms = negu_runtime::AtomTable::with_builtins();
    let builtins = Instant::now();
    let intrinsics =
        negu_builtins::bootstrap_with_library::<MODERN>(&mut heap, &mut atoms).unwrap();
    let end = Instant::now();
    println!(
        "modern={MODERN} atoms_ns={} library_ns={} atoms={} indirect={}",
        (builtins - start).as_nanos(),
        (end - builtins).as_nanos(),
        atoms.len(),
        heap.indirect_storage_bytes()
    );
    std::hint::black_box(intrinsics);
}

#[test]
#[ignore = "AH2–AK4: diagnóstico de release con contadores activos"]
fn profile_install_and_dispatch() {
    bootstrap::<false>();
    bootstrap::<true>();
    for name in [
        "startup",
        "rules-short",
        "app-bundle",
        "richards",
        "deltablue",
    ] {
        let path = format!(
            "{}/../../benchmarks/workloads/{name}.js",
            env!("CARGO_MANIFEST_DIR")
        );
        let src = std::fs::read_to_string(path).unwrap();
        let mut oracle = None;
        for reference in [true, false] {
            let opts = CompileOptions { emit_debug: false };
            let bytes = if reference {
                negu_compiler::compile_to_nbc_reference(&src, opts)
            } else {
                negu_compiler::compile_to_nbc(&src, opts)
            }
            .unwrap();
            let size = bytes.len();
            let start = Instant::now();
            let image = Arc::<[u8]>::from(bytes);
            let copied = Instant::now();
            let module = Engine::new(1).load_nbc_arc(image).unwrap();
            println!(
                "case={name} reference={reference} size={size} copy_ns={} verify_ns={}",
                (copied - start).as_nanos(),
                copied.elapsed().as_nanos()
            );
            for (tier, budget) in [
                (ExecutionTier::T0, 0),
                (ExecutionTier::T1, 0),
                (ExecutionTier::T1, 16 * 1024),
                (ExecutionTier::T1, 256 * 1024),
            ] {
                if reference && tier != ExecutionTier::T0 {
                    continue;
                }
                let engine = Engine::builder()
                    .instruction_budget(500_000_000)
                    .execution_tier(tier)
                    .ic_budget_bytes(budget)
                    .build();
                let begin = Instant::now();
                let mut ctx = engine.create_context().unwrap();
                let create_ns = begin.elapsed().as_nanos();
                inventory("empty", &ctx);
                let output = Rc::new(RefCell::new(Vec::new()));
                let sink = Rc::clone(&output);
                Engine::register_native(
                    &mut ctx,
                    "print",
                    1,
                    Engine::make_host_callback(move |ctx, _, args| {
                        sink.borrow_mut().push(
                            args.iter()
                                .map(|&v| ctx.format_value(v))
                                .collect::<Vec<_>>(),
                        );
                        Ok(Value::UNDEFINED)
                    }),
                )
                .unwrap();
                ctx.tier1.set_counters_enabled(true);
                let install = Instant::now();
                let program = engine
                    .install_module(&mut ctx, Arc::clone(&module))
                    .unwrap();
                let install_ns = install.elapsed().as_nanos();
                engine.invoke(&mut ctx, program).unwrap();
                while engine.poll_jobs(&mut ctx, 512).unwrap() != 0 {}
                assert!(!output.borrow().is_empty(), "{name}");
                assert_eq!(
                    oracle.get_or_insert_with(|| output.borrow().clone()),
                    &*output.borrow(),
                    "{name}"
                );
                let stats = ctx.tier1.stats();
                assert!(stats.ic_table_bytes <= budget);
                println!(
                    "tier={tier:?} budget={budget} create_ns={create_ns} install_ns={install_ns} {stats:?}"
                );
                inventory("first", &ctx);
                engine.uninstall(&mut ctx, program).unwrap();
                ctx.collect_garbage();
                inventory("uninstalled", &ctx);
            }
        }
    }
}

#[test]
fn intrinsic_mutations_are_local_to_each_context() {
    let engine = Engine::new(50_000);
    let mut first = engine.create_context().unwrap();
    let mut second = engine.create_context().unwrap();
    let changed = engine
        .eval_in(
            &mut first,
            r#"
        var keys = Object.getOwnPropertyNames(globalThis);
        var listed = keys.indexOf("Map") >= 0;
        var removed = delete globalThis.Map;
        globalThis.Set = 42;
        listed && removed && typeof Map === "undefined" && Set === 42;
    "#,
        )
        .unwrap();
    assert_eq!(first.format_value(changed), "true");
    let untouched = engine
        .eval_in(
            &mut second,
            r#"
        var valid = ["Map", "Set", "WeakMap", "WeakSet"].every(function(name) {
            var d = Object.getOwnPropertyDescriptor(globalThis, name);
            return d.value === globalThis[name] && d.writable && d.configurable && !d.enumerable;
        });
        Object.freeze(Map.prototype);
        valid && Object.isFrozen(Map.prototype) && new Set().size === 0;
    "#,
        )
        .unwrap();
    assert_eq!(second.format_value(untouched), "true");
}

#[test]
fn calls_keep_missing_extra_and_captured_arguments_across_tiers() {
    let src = r#"
        function capture(a,b,c) {
            var n = arguments.length;
            return function(step) {
                a += step;
                return [a,b,typeof c,n].join("/");
            };
        }
        var f = capture(1,2);
        var g = capture(10,20,30,40);
        f(3) + "|" + g(2) + "|" + f(4);
    "#;
    let bytes = Engine::new(50_000).compile_to_nbc_compact(src).unwrap();
    for (tier, limit) in [
        (ExecutionTier::T0, 0),
        (ExecutionTier::T1, 0),
        (ExecutionTier::T1, 256 * 1024),
    ] {
        let engine = Engine::builder()
            .execution_tier(tier)
            .ic_budget_bytes(limit)
            .build();
        let mut ctx = engine.create_context().unwrap();
        let module = engine.load_nbc(&bytes).unwrap();
        let value = engine.run_module(&mut ctx, module).unwrap();
        assert_eq!(
            ctx.format_value(value),
            "4/2/undefined/2|12/20/number/4|8/2/undefined/2"
        );
    }
}

#[test]
fn bootstrap_keeps_final_shapes_without_sharing_mutable_prototypes() {
    let engine = Engine::new(100_000);
    let mut ctx = engine.create_context().unwrap();
    let initial = ctx.heap_diagnostics();
    assert!(initial.shapes_count < 400, "{initial:?}");
    let result = engine
        .eval_in(
            &mut ctx,
            r#"
        var a = Object.create(Array.prototype);
        var b = Object.create(Array.prototype);
        function read(o) { return o.marker; }
        Array.prototype.marker = 1;
        for (var i = 0; i < 100; i++) read(a);
        var before = read(b);
        Object.defineProperty(Array.prototype, "marker", {value: 2, configurable: true});
        var after = read(a);
        delete Array.prototype.marker;
        [before, after, typeof read(b), typeof String.prototype.marker,
         typeof Math.marker, typeof JSON.marker].join(",");
    "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(result),
        "1,2,undefined,undefined,undefined,undefined"
    );
}

#[test]
fn rope_builtins_flatten_once_and_preserve_utf16_surrogates() {
    let engine = Engine::new(500_000);
    let mut ctx = engine.create_context().unwrap();
    let result = engine
        .eval_in(
            &mut ctx,
            r#"
        var base = "  ";
        for (var i = 0; i < 40; i++) base += "ab";
        base += "\uD800xy  ";
        var s1 = base.slice(2, 6);
        var s2 = base.slice(82, 85);
        var idx = base.indexOf("\uD800x");
        var tr = base.trim();
        var rp = base.slice(2, 4).repeat(3);
        var ok1 = s1 === "abab";
        var ok2 = s2.length === 3 && s2.charCodeAt(0) === 0xD800 && s2.charCodeAt(1) === 120;
        var ok3 = idx === 82;
        var ok4 = tr.length === 83 && tr.charCodeAt(80) === 0xD800;
        var ok5 = rp === "ababab";
        [ok1, ok2, ok3, ok4, ok5, "plain".trim() === "plain", "x".repeat(1) === "x"].join(",");
    "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(result),
        "true,true,true,true,true,true,true"
    );
}

#[test]
fn aj3_readonly_captures_preserve_hoisting_mutation_loops_arguments_eval_and_tdz() {
    let engine = Engine::new(200_000);
    let mut ctx = engine.create_context().unwrap();
    let result = engine
        .eval_in(
            &mut ctx,
            r#"
        // (a) parámetro inmutable capturado
        function mkAdd(step) { return function(x) { return x + step; }; }
        var a = mkAdd(7)(5) === 12;

        // (b) const inmutable capturado por expresión/flecha (sin FunctionDecl izada)
        function mkConst() { const k = 9; var f = function(x) { return x + k; }; return f(4); }
        var b = mkConst() === 13;

        // (c) var/FunctionDecl izada: debe leer 3, nunca undefined
        function hoistedVar() {
            var out = f();
            var k = 3;
            function f() { return k; }
            return [out, f()].join(":");
        }
        var c = hoistedVar() === ":3";
        function hoistedInit() {
            var k = 3;
            function f() { return k; }
            return f();
        }
        var c2 = hoistedInit() === 3;

        // (d) mutación desde closure y desde padre
        function mutChild(x) {
            var g = function() { x = x + 10; return x; };
            return g() + x;
        }
        function mutParent(x) {
            var g = function() { return x; };
            x = 20;
            return g();
        }
        var d = mutChild(2) === 24 && mutParent(1) === 20;

        // (e) for (let i = ...) por iteración
        var fns = [];
        for (let i = 0; i < 4; i++) { fns.push(function() { return i; }); }
        var e = fns.map(function(fn) { return fn(); }).join(",") === "0,1,2,3";

        // (f) arguments presente (uses_args desactiva captura por valor de parámetros; paridad con QuickJS-ng)
        function argMut(x) {
            var g = function() { return x; };
            arguments[0] = 99;
            return g() + ":" + arguments[0];
        }
        var f_ok = argMut(1) === "1:99";

        // (g) eval presente en ámbito hijo (forzado a Cell si eval lee/escribe)
        function withEval(x) {
            var g = function() { return x; };
            try { eval("x = 42"); } catch (_) {}
            return g();
        }
        var g_ok = typeof withEval(1) === "number";

        // (h) TDZ antes de inicializar const capturado
        var h_ok = false;
        try {
            (function() {
                const selfRef = (function() { return selfRef; })();
                return selfRef;
            })();
        } catch (err) {
            h_ok = err instanceof ReferenceError;
        }
        function selfInitDeferred() {
            var capture;
            const val = (capture = function() { return val; }, 42);
            return capture();
        }
        var h2_ok = selfInitDeferred() === 42;

        [a, b, c, c2, d, e, f_ok, g_ok, h_ok, h2_ok].join(",");
    "#,
        )
        .unwrap();
    assert_eq!(
        ctx.format_value(result),
        "true,true,true,true,true,true,true,true,true,true"
    );
}

#[test]
fn aj_sort_comparator_nested_calls_respect_reg_top() {
    let engine = Engine::new(200_000);
    let mut ctx = engine.create_context().unwrap();
    let result = engine
        .eval_in(
            &mut ctx,
            r#"
        function cmp(a, b, order) {
            if (a === b) return 0;
            return a < b ? -order : order;
        }
        function makeNested() {
            function f(a, b) { return cmp(a, b, 1); }
            return f;
        }
        var arr = [5, 1, 4, 1, 3];
        // Pre-crece el pool de registros de la pila antes de ordenar
        (function grow(n) {
            var x = n, y = n + 1, z = n + 2;
            if (n > 0) return grow(n - 1) + x - y + z;
            return 0;
        })(12);
        arr.sort(makeNested());
        var threw = false;
        try {
            [3, 1, 2].sort(function(a, b) {
                if (a === 1 || b === 1) throw new RangeError("boom");
                return cmp(a, b, 1);
            });
        } catch (e) {
            threw = e instanceof RangeError;
        }
        var after = [9, 2, 7].sort(function(a, b) { return cmp(a, b, -1); });
        arr.join(",") + "|" + threw + "|" + after.join(",");
    "#,
        )
        .unwrap();
    assert_eq!(ctx.format_value(result), "1,1,3,4,5|true|9,7,2");
}

#[cfg(feature = "full")]
#[test]
fn global_and_property_pairs_charge_every_step_with_and_without_hooks() {
    use std::ops::ControlFlow;
    let source = r#"
        var total = 0, v = 1, item = { price: 1 };
        for (var n = 0; n < 600; n++) {
            total += v * 3 + item.price;
            if (n === 50) v = 2147483647;
            if (n === 51) v = { valueOf() { return 2; } };
            if (n === 53) v = 1;
        }
        v = -0;
        total + "/" + 1 / (v * 3);
    "#;
    let image = Engine::new(1).compile_to_nbc_compact(source).unwrap();
    let mut reference = None;
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        for hooks in [true, false] {
            let engine = Engine::builder()
                .execution_tier(tier)
                .instruction_budget(100_000)
                .build();
            let mut ctx = engine.create_context().unwrap();
            let steps = Rc::new(std::cell::Cell::new(0_usize));
            if hooks {
                let counter = steps.clone();
                ctx.set_debug_hook(move |_| {
                    counter.set(counter.get() + 1);
                    ControlFlow::Continue(())
                });
            }
            let result = engine
                .run_module(&mut ctx, engine.load_nbc(&image).unwrap())
                .unwrap();
            let used = 100_000 - ctx.last_budget_left;
            let output = ctx.format_value(result);
            assert!(output.ends_with("/-Infinity"));
            if hooks {
                assert_eq!(steps.get(), used);
            }
            let pair = (output, used);
            assert_eq!(&*reference.get_or_insert_with(|| pair.clone()), &pair);
        }
    }
}

#[cfg(feature = "nano")]
#[test]
#[ignore = "AI4: cinco minutos por perfil, cuatro ventanas con GC explícito"]
fn stationary_rules() {
    use std::time::Duration;
    let nano = std::env::var_os("NEGU_AUDIT_NANO").is_some();
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(50_000_000)
        .build();
    let mut ctx = if nano {
        VmContext::nano(Default::default()).unwrap()
    } else {
        engine.create_context().unwrap()
    };
    let rules = include_str!("../../../benchmarks/workloads/persistent/dev-rules-batch.js");
    let driver = r#"
        resetState();
        var sum = 0;
        for (var j = 0; j < 22; j++) sum = (sum + runBatch(j)) | 0;
        verifyFinal(sum, 22) + ":" + sum;
    "#;
    let [init, batch] = [rules, driver].map(|src| {
        let module = engine
            .load_nbc(&engine.compile_to_nbc_compact(src).unwrap())
            .unwrap();
        if nano {
            negu_vm::install_nano_program(&mut ctx, module).unwrap()
        } else {
            engine.install_module(&mut ctx, module).unwrap()
        }
    });
    let execute = |ctx: &mut VmContext, program| {
        if nano {
            negu_vm::invoke_nano_program(ctx, program, 50_000_000).unwrap()
        } else {
            engine.invoke(ctx, program).unwrap()
        }
    };
    execute(&mut ctx, init);
    let roots = ctx.roots.len();
    let mut live = [0; 4];
    for (window, bytes) in live.iter_mut().enumerate() {
        let begin = Instant::now();
        let mut runs = 0;
        while begin.elapsed() < Duration::from_secs(75) {
            let value = execute(&mut ctx, batch);
            assert_eq!(ctx.format_value(value), "1:355552");
            runs += 1;
        }
        ctx.collect_garbage();
        assert_eq!(ctx.roots.len(), roots);
        assert_eq!(ctx.jobs.len(), 0);
        let h = ctx.heap_diagnostics();
        *bytes = h.allocated_bytes;
        println!(
            "nano={nano} full={} window={} runs={runs} live={bytes} peak={} roots={roots}",
            cfg!(feature = "full"),
            window + 1,
            h.peak_bytes
        );
    }
    assert!(live[3] * 100 <= live[1] * 102);
}
