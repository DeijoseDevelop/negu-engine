//! Medición en el host. Las pausas excluyen la escritura de resultados.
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

fn main() -> Result<(), String> {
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
    for workload in ["object-shapes", "array-ops", "richards", "deltablue"] {
        let src = fs::read_to_string(format!("benchmarks/workloads/{workload}.js"))
            .map_err(|e| e.to_string())?;
        let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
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
        engine
            .eval_in(&mut ctx, &src)
            .map_err(|e| format!("{workload}: {e:?}"))?;
        let mut cycles = samples.borrow_mut();
        for (ns, bytes) in cycles.iter() {
            println!("gc,{profile},{workload},{ns},{bytes}");
        }
        cycles.sort_unstable();
        let q = |p: usize| {
            cycles
                .get((cycles.len() * p).div_ceil(100).saturating_sub(1))
                .map_or_else(|| "NA".into(), |v| v.0.to_string())
        };
        println!(
            "summary,{profile},{workload},{},{},{},{},{}",
            cycles.len(),
            q(50),
            q(95),
            q(99),
            cycles.iter().map(|s| s.1).sum::<usize>()
        );
    }
    Ok(())
}
