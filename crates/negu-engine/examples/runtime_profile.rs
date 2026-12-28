//! Benchmark reproducible de las 6 familias de runtime/biblioteca (`H1`–`H6`)
//! con datos pequeños, grandes, retenidos y estado en reposo.
use std::time::Instant;

use negu_engine::{Engine, Value};

fn median(mut xs: Vec<u64>) -> u64 {
    xs.sort_unstable();
    xs[xs.len() / 2]
}

fn measure_family(name: &str, src: &str) -> Result<String, String> {
    let budget = 200_000_000;
    let engine = Engine::builder().instruction_budget(budget).build();
    let nbc = engine
        .compile_to_nbc_compact(src)
        .map_err(|e| format!("{name} compile: {e:?}"))?;
    let module = engine
        .load_nbc(&nbc)
        .map_err(|e| format!("{name} load: {e:?}"))?;

    let idle_ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
    let idle_alloc = idle_ctx.heap_diagnostics().allocated_bytes;
    let idle_shapes = idle_ctx.heap.shapes.len();
    drop(idle_ctx);

    let run_once = || -> Result<(u64, usize, usize, usize, usize), String> {
        let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
        Engine::register_native(
            &mut ctx,
            "print",
            1,
            Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
        )
        .map_err(|e| format!("{e:?}"))?;
        let t0 = Instant::now();
        let _ = engine
            .run_module(&mut ctx, std::sync::Arc::clone(&module))
            .map_err(|e| format!("{name} run: {e:?}"))?;
        let _ = engine
            .poll_jobs(&mut ctx, 10_000)
            .map_err(|e| format!("{name} poll: {e:?}"))?;
        let ns = t0.elapsed().as_nanos() as u64;
        let before_gc = ctx.heap_diagnostics().allocated_bytes;
        let _ = ctx.collect_garbage();
        let d = ctx.heap_diagnostics();
        let shapes = ctx.heap.shapes.len();
        Ok((ns, before_gc, d.allocated_bytes, d.peak_bytes, shapes))
    };

    let first = match run_once() {
        Ok(v) => v,
        Err(err) => {
            eprintln!("{name}: ERROR ({err})");
            return Ok(format!(
                "{{\"family\":\"{name}\",\"status\":\"error\",\"error\":\"{}\",\"idle_alloc_b\":{idle_alloc},\"idle_shapes\":{idle_shapes}}}",
                err.replace('"', "'")
            ));
        }
    };
    let _ = first;
    let mut times = Vec::with_capacity(5);
    let mut last = (0, 0, 0, 0);
    for _ in 0..5 {
        let (ns, b_gc, a_gc, pk, sh) = run_once()?;
        times.push(ns);
        last = (b_gc, a_gc, pk, sh);
    }
    let med = median(times);
    eprintln!(
        "{name}: {:.2} ms (shapes {idle_shapes}->{}, alloc {idle_alloc}->{}/{}, peak {})",
        med as f64 / 1e6,
        last.3,
        last.0,
        last.1,
        last.2
    );
    Ok(format!(
        "{{\"family\":\"{name}\",\"status\":\"ok\",\"median_ns\":{med},\"idle_alloc_b\":{idle_alloc},\"idle_shapes\":{idle_shapes},\"before_gc_b\":{},\"after_gc_b\":{},\"peak_b\":{},\"shapes\":{}}}",
        last.0, last.1, last.2, last.3
    ))
}

fn main() -> Result<(), String> {
    let families: [(&str, &str); 6] = [
        (
            "h1_shapes_proto",
            r#"
            var proto = { base: 1, get v() { return this.base; } };
            var keep = [];
            for (var i = 0; i < 600; i++) {
                var o = {};
                Object.setPrototypeOf(o, proto);
                o.x = i;
                o.y = i + 1;
                if (i < 50) keep.push(o);
            }
            var dict = {};
            for (var j = 0; j < 100; j++) dict["k" + j] = j;
            delete dict.k50;
            dict.k50 = 999;
            keep.length + dict.k50;
            "#,
        ),
        (
            "h2_arrays_holes",
            r#"
            var arr = [];
            for (var i = 0; i < 2000; i++) arr.push((i * 73) % 97);
            arr.sort(function(a, b) { return a - b; });
            var sparse = new Array(200);
            sparse[0] = 1;
            sparse[100] = undefined;
            sparse[199] = 3;
            var mapped = sparse.map(function(v) { return v === undefined ? -1 : v; });
            var sl = arr.slice(100, 1500).concat([1, 2, 3]);
            var ta = new Uint32Array(1000);
            for (var j = 0; j < ta.length; j++) ta[j] = j * 3;
            sl.length + mapped[100] + ta[999];
            "#,
        ),
        (
            "h3_strings_atoms",
            r#"
            var keys = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta"];
            var obj = { alpha: 1, beta: 2, gamma: 3, delta: 4, epsilon: 5, zeta: 6, eta: 7, theta: 8 };
            var sum = 0;
            for (var i = 0; i < 5000; i++) sum += obj[keys[i & 7]];
            var rope = "";
            for (var j = 0; j < 4000; j++) rope += "ab";
            var u16 = "A😀\uD800B";
            sum + rope.charCodeAt(7999) + u16.length;
            "#,
        ),
        (
            "h4_closures_classes",
            r#"
            function makeCtor() {
                function Box(n) {
                    if (!(this instanceof Box)) return new Box(n);
                    this.n = n;
                }
                Box.prototype = { get() { return this.n; } };
                return Box;
            }
            var Box = makeCtor();
            class Base {
                #x = 1;
                constructor(v) { this.#x = v; }
                val() { return this.#x; }
            }
            class Sub extends Base {
                val() { return super.val() + 1; }
            }
            var acc = 0;
            for (var i = 0; i < 1000; i++) {
                var b = new Box(i);
                var s = new Sub(i);
                acc += b.get() + s.val();
            }
            acc;
            "#,
        ),
        (
            "h5_promises_jobs",
            r#"
            var count = 0;
            for (var i = 0; i < 2000; i++) {
                Promise.resolve(i).then(function(v) { count += v; });
            }
            count;
            "#,
        ),
        (
            "h6_json_regexp_bigint",
            r#"
            var data = [];
            for (var i = 0; i < 200; i++) data.push({ id: i, name: "item_" + i, ok: (i & 1) === 0 });
            var text = JSON.stringify(data);
            var back = JSON.parse(text);
            var re = /^(\w+)=(\d+)$/;
            var hits = 0;
            for (var j = 0; j < 500; j++) {
                if (re.test("key=" + j)) hits++;
            }
            var bi = 1n;
            for (var k = 1n; k <= 100n; k = k + 1n) bi = bi * k;
            back.length + hits + (bi > 0n ? 1 : 0);
            "#,
        ),
    ];

    println!("[");
    for (i, (name, src)) in families.iter().enumerate() {
        let row = measure_family(name, src)?;
        let comma = if i + 1 < families.len() { "," } else { "" };
        println!("  {row}{comma}");
    }
    println!("]");
    Ok(())
}
