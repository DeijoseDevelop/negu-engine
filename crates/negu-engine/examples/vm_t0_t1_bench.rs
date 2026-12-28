//! Benchmark reproducible de T0, T1 (por presupuesto de IC) y Nano dinámico (`F1`/`G1`).
use std::fs;
use std::sync::Arc;
use std::time::Instant;

use negu_engine::{Engine, ExecutionTier, HeapConfig, Nano, Value};

fn stats(mut xs: Vec<u64>) -> (u64, u64, u64) {
    xs.sort_unstable();
    (xs[0], xs[xs.len() / 2], xs[xs.len() - 1])
}

fn measure_mode(
    name: &str,
    label: &str,
    nbc: &Arc<[u8]>,
    tier: ExecutionTier,
    ic_budget: usize,
    is_nano: bool,
) -> Result<String, String> {
    let budget = 500_000_000;
    let runs = if matches!(name, "richards" | "deltablue" | "closures") {
        3usize
    } else {
        5usize
    };
    let run_once = || -> Result<(u64, usize, usize), String> {
        let t0 = Instant::now();
        let (alloc_bytes, ic_bytes) = if is_nano {
            let mut nano =
                Nano::new(budget, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
            nano.register_native(
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let _ = nano
                .run(Arc::clone(nbc))
                .map_err(|e| format!("{name}/{label}: {e:?}"))?;
            (nano.heap_diagnostics().allocated_bytes, 0usize)
        } else {
            let engine = Engine::builder()
                .instruction_budget(budget)
                .execution_tier(tier)
                .ic_budget_bytes(ic_budget)
                .build();
            let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
            Engine::register_native(
                &mut ctx,
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let mod_v = engine
                .load_nbc_arc(Arc::clone(nbc))
                .map_err(|e| format!("{e:?}"))?;
            let _ = engine
                .run_module(&mut ctx, mod_v)
                .map_err(|e| format!("{name}/{label}: {e:?}"))?;
            let _ = engine
                .poll_jobs(&mut ctx, 10_000)
                .map_err(|e| format!("{e:?}"))?;
            (
                ctx.heap_diagnostics().allocated_bytes,
                ctx.tier1.ic_table_bytes(),
            )
        };
        Ok(((t0.elapsed().as_nanos()) as u64, alloc_bytes, ic_bytes))
    };

    // 1 calentamiento.
    let _ = run_once()?;
    let mut times = Vec::with_capacity(runs);
    let mut last_alloc = 0usize;
    let mut last_ic = 0usize;
    for _ in 0..runs {
        let (ns, ab, ic) = run_once()?;
        times.push(ns);
        last_alloc = ab;
        last_ic = ic;
    }
    let (min_ns, med_ns, max_ns) = stats(times);
    eprintln!("{name}/{label}: {:.2} ms", med_ns as f64 / 1e6);
    Ok(format!(
        "{{\"workload\":\"{name}\",\"mode\":\"{label}\",\"min_ns\":{min_ns},\"median_ns\":{med_ns},\"max_ns\":{max_ns},\"allocated_bytes\":{last_alloc},\"ic_table_bytes\":{last_ic}}}"
    ))
}

fn main() -> Result<(), String> {
    let compiler = Engine::new(500_000_000);
    let workloads = [
        "startup",
        "fibonacci",
        "arithmetic-loop",
        "string-build",
        "array-ops",
        "object-shapes",
        "closures",
        "richards",
        "deltablue",
        "rules-short",
        "service-steady",
        "plugin-sandbox",
        "promises-burst",
        "host-calls",
    ];
    let configs = [
        ("t0", ExecutionTier::T0, 0usize, false),
        ("t1-0", ExecutionTier::T1, 0usize, false),
        ("t1-4k", ExecutionTier::T1, 4 * 1024, false),
        ("t1-256k", ExecutionTier::T1, 256 * 1024, false),
        ("t1-1m", ExecutionTier::T1, 1024 * 1024, false),
        ("nano", ExecutionTier::T0, 0usize, true),
    ];
    let mut rows = Vec::new();
    for name in workloads {
        let src = fs::read_to_string(format!("benchmarks/workloads/{name}.js"))
            .map_err(|e| format!("{name}: {e}"))?;
        let raw = compiler
            .compile_to_nbc_compact(&src)
            .map_err(|e| format!("{name}: {e:?}"))?;
        let nbc: Arc<[u8]> = Arc::from(raw.into_boxed_slice());
        for &(label, tier, ic_budget, is_nano) in &configs {
            if is_nano && name == "promises-burst" {
                continue;
            }
            rows.push(measure_mode(name, label, &nbc, tier, ic_budget, is_nano)?);
        }
    }
    println!("[");
    for (i, r) in rows.iter().enumerate() {
        let comma = if i + 1 < rows.len() { "," } else { "" };
        println!("  {r}{comma}");
    }
    println!("]");
    Ok(())
}
