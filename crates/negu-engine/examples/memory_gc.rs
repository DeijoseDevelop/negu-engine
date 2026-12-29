//! Medición GC en el host (cargas base + escenarios transitorio y retenido, A6).
//! Las pausas excluyen la escritura de resultados.
use negu_engine::{Engine, Value, VmContext};
use std::{
    cell::{Cell, RefCell},
    fs,
    rc::Rc,
    time::Instant,
};

thread_local! {static START:Cell<Option<Instant>>=const {Cell::new(None)};}
fn start() {
    START.set(Some(Instant::now()));
}

const TRANSIENT_JS: &str = r#"
var acc = 0;
for (var i = 0; i < 40000; i++) {
    var o = { a: i, b: i + 1, c: "k" + (i & 31) };
    acc += o.a + o.b;
}
print(acc);
"#;

const RETAINED_JS: &str = r#"
var live = [];
for (var i = 0; i < 4000; i++) {
    live.push({ id: i, arr: [i, i + 1, i + 2], tag: "keep" + i });
}
var acc = 0;
for (var j = 0; j < 30000; j++) {
    var tmp = { x: j, y: [j, j & 7], z: "t" + (j & 15) };
    acc += tmp.x + live[j % 4000].id;
}
print(acc + ":" + live.length);
"#;

fn run_gc_case(
    engine: &Engine,
    profile: &str,
    name: &str,
    src: &str,
    adaptive: Option<(usize, usize)>,
) -> Result<(), String> {
    let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
    if let Some((headroom_kib, max_growth_pct)) = adaptive {
        ctx.heap
            .set_adaptive_policy(headroom_kib * 1024, max_growth_pct);
    }
    Engine::register_native(
        &mut ctx,
        "print",
        1,
        Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
    )
    .map_err(|e| format!("{e:?}"))?;
    let samples = Rc::new(RefCell::new(Vec::new()));
    let out = samples.clone();
    ctx.heap.set_gc_start_hook(start);
    ctx.heap.set_gc_hook(Some(Box::new(move |cycle| {
        if let Some(t) = START.take() {
            out.borrow_mut()
                .push((t.elapsed().as_nanos(), cycle.reclaimed_bytes));
        }
    })));
    let t0 = Instant::now();
    engine
        .eval_in(&mut ctx, src)
        .map_err(|e| format!("{name}: {e:?}"))?;
    let _ = engine.poll_jobs(&mut ctx, 10_000);
    let wall_us = t0.elapsed().as_micros();
    let live_after = ctx.heap_diagnostics().allocated_bytes;
    let peak = ctx.heap_diagnostics().peak_bytes;
    let mut cycles = samples.borrow_mut();
    for (ns, bytes) in cycles.iter() {
        println!("gc,{profile},{name},{ns},{bytes}");
    }
    cycles.sort_unstable();
    let q = |p: usize| {
        cycles
            .get((cycles.len() * p).div_ceil(100).saturating_sub(1))
            .map_or_else(|| "NA".into(), |v| v.0.to_string())
    };
    println!(
        "summary,{profile},{name},{},{},{},{},{},{live_after},{peak},{wall_us}",
        cycles.len(),
        q(50),
        q(95),
        q(99),
        cycles.iter().map(|s| s.1).sum::<usize>(),
    );
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut adaptive = None;
    let mut with_ac6 = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--adaptive" => {
                let headroom_kib = args
                    .get(i + 1)
                    .ok_or("falta headroom_kib")?
                    .parse::<usize>()
                    .map_err(|_| "headroom_kib inválido")?;
                let max_growth_pct = args
                    .get(i + 2)
                    .ok_or("falta max_growth_pct")?
                    .parse::<usize>()
                    .map_err(|_| "max_growth_pct inválido")?;
                adaptive = Some((headroom_kib, max_growth_pct));
                i += 3;
            }
            "--with-ac6" => {
                with_ac6 = true;
                i += 1;
            }
            other => return Err(format!("flag desconocida: {other}")),
        }
    }
    let engine = Engine::builder().instruction_budget(1_000_000_000).build();
    let profile = if cfg!(feature = "full") {
        "full"
    } else {
        "core"
    };
    for name in [profile, "nano"] {
        if profile == "full" && name == "nano" {
            continue;
        }
        let mut contexts = Vec::new();
        let mut bytes = 0;
        for count in 1..=50 {
            let ctx = if name == "nano" {
                VmContext::nano(Default::default()).map_err(|e| format!("{e:?}"))?
            } else {
                engine.create_context().map_err(|e| format!("{e:?}"))?
            };
            bytes += ctx.heap_diagnostics().allocated_bytes;
            contexts.push(ctx);
            if matches!(count, 1 | 10 | 50) {
                println!("heap,{name},{count},{bytes}");
            }
        }
        std::hint::black_box(&contexts);
    }
    let mut workloads = vec!["object-shapes", "array-ops", "richards", "deltablue"];
    if with_ac6 {
        workloads.push("json-roundtrip");
        workloads.push("plugin-sandbox");
    }
    for workload in workloads {
        let src = fs::read_to_string(format!("benchmarks/workloads/{workload}.js"))
            .map_err(|e| e.to_string())?;
        run_gc_case(&engine, profile, workload, &src, adaptive)?;
    }
    run_gc_case(&engine, profile, "gc-transient", TRANSIENT_JS, adaptive)?;
    run_gc_case(&engine, profile, "gc-retained", RETAINED_JS, adaptive)?;
    Ok(())
}
