//! Medición separada de fases del ciclo de vida en el propio proceso host (A2).
//! Separa compilación/codificación, verificación, instalación, primera respuesta,
//! ejecución estable, reutilización y destrucción, junto con memoria privada.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use negu_engine::{DEFAULT_IC_BUDGET_BYTES, Engine, ExecutionTier, HeapConfig, Nano, Value};

#[derive(Clone, Copy)]
struct Smaps {
    rss_kib: u64,
    pss_kib: u64,
    private_dirty_kib: u64,
}

fn read_smaps_self() -> Option<Smaps> {
    let text = fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let mut rss = None;
    let mut pss = None;
    let mut dirty = None;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else {
            continue;
        };
        let Some(v) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "Rss:" => rss = Some(v),
            "Pss:" => pss = Some(v),
            "Private_Dirty:" => dirty = Some(v),
            _ => {}
        }
    }
    Some(Smaps {
        rss_kib: rss?,
        pss_kib: pss?,
        private_dirty_kib: dirty?,
    })
}

fn median_ns(mut vals: Vec<u128>) -> u128 {
    if vals.is_empty() {
        return 0;
    }
    vals.sort_unstable();
    let mid = vals.len() / 2;
    if vals.len().is_multiple_of(2) {
        (vals[mid - 1] + vals[mid]) / 2
    } else {
        vals[mid]
    }
}

fn fmt_opt_u64(v: Option<u64>) -> String {
    v.map_or_else(|| "null".into(), |n| n.to_string())
}

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut workload = String::from("startup");
    let mut tier_str = String::from("t1");
    let mut profile = String::from("core");
    let mut runs: usize = 5;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--workload" => {
                workload = args.get(i + 1).ok_or("falta --workload")?.clone();
                i += 2;
            }
            "--tier" => {
                tier_str = args.get(i + 1).ok_or("falta --tier")?.clone();
                i += 2;
            }
            "--profile" => {
                profile = args.get(i + 1).ok_or("falta --profile")?.clone();
                i += 2;
            }
            "--runs" => {
                runs = args
                    .get(i + 1)
                    .ok_or("falta --runs")?
                    .parse()
                    .map_err(|e| format!("--runs inválido: {e}"))?;
                i += 2;
            }
            other => return Err(format!("opción desconocida: {other}")),
        }
    }
    let tier = match tier_str.as_str() {
        "t0" => ExecutionTier::T0,
        "t1" => ExecutionTier::T1,
        other => return Err(format!("tier inválido: {other}")),
    };
    let path = PathBuf::from(format!("benchmarks/workloads/{workload}.js"));
    let src = fs::read_to_string(&path).map_err(|e| format!("{path:?}: {e}"))?;
    let engine = Engine::builder()
        .instruction_budget(200_000_000)
        .execution_tier(tier)
        .build();

    let t_ce = Instant::now();
    let nbc = engine
        .compile_to_nbc_compact(&src)
        .map_err(|e| format!("{e:?}"))?;
    let compile_encode_ns = t_ce.elapsed().as_nanos();
    let image_bytes = nbc.len();

    let t_ver = Instant::now();
    let verified = engine.load_nbc(&nbc).map_err(|e| format!("{e:?}"))?;
    let verify_ns = t_ver.elapsed().as_nanos();

    let mut install_samples = Vec::new();
    let mut steady_samples = Vec::new();
    let mut destroy_samples = Vec::new();
    let mut first_response_ns = 0u128;
    let mut live_bytes = 0usize;
    let mut peak_bytes = 0usize;
    let mut smaps_after = None;
    let mut reserved_capacity: Option<u64> = None;
    let ic_bytes: Option<u64> = if profile == "nano" || tier == ExecutionTier::T0 {
        Some(0)
    } else {
        Some(DEFAULT_IC_BUDGET_BYTES as u64)
    };

    for r in 0..runs {
        if profile == "nano" {
            let t_inst = Instant::now();
            let mut nano =
                Nano::new(200_000_000, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
            nano.register_native(
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let inst_ns = t_inst.elapsed().as_nanos();

            let t_run = Instant::now();
            let _ = nano
                .run_module(std::sync::Arc::clone(&verified))
                .map_err(|e| format!("{e:?}"))?;
            let run_ns = t_run.elapsed().as_nanos();
            if r == 0 {
                first_response_ns = run_ns;
                let diag = nano.heap_diagnostics();
                live_bytes = diag.allocated_bytes;
                peak_bytes = diag.peak_bytes;
                smaps_after = read_smaps_self();
                #[cfg(feature = "fixed-handles")]
                {
                    reserved_capacity = Some(nano.handle_storage_bytes() as u64);
                }
                #[cfg(not(feature = "fixed-handles"))]
                {
                    reserved_capacity = None;
                }
            }
            let t_drop = Instant::now();
            drop(nano);
            let drop_ns = t_drop.elapsed().as_nanos();
            install_samples.push(inst_ns);
            steady_samples.push(run_ns);
            destroy_samples.push(drop_ns);
        } else {
            let t_inst = Instant::now();
            let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
            Engine::register_native(
                &mut ctx,
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let inst_ns = t_inst.elapsed().as_nanos();

            let t_run = Instant::now();
            let _ = engine
                .run_module(&mut ctx, std::sync::Arc::clone(&verified))
                .map_err(|e| format!("{e:?}"))?;
            let run_ns = t_run.elapsed().as_nanos();
            let _ = engine.poll_jobs(&mut ctx, 10_000);
            if r == 0 {
                first_response_ns = run_ns;
                let diag = ctx.heap_diagnostics();
                live_bytes = diag.allocated_bytes;
                peak_bytes = diag.peak_bytes;
                smaps_after = read_smaps_self();
            }
            let t_drop = Instant::now();
            drop(ctx);
            let drop_ns = t_drop.elapsed().as_nanos();
            install_samples.push(inst_ns);
            steady_samples.push(run_ns);
            destroy_samples.push(drop_ns);
        }
    }

    let (rss, pss, dirty) = match smaps_after {
        Some(s) => (Some(s.rss_kib), Some(s.pss_kib), Some(s.private_dirty_kib)),
        None => (None, None, None),
    };
    println!(
        "{{\"workload\":\"{workload}\",\"profile\":\"{profile}\",\"tier\":\"{tier_str}\",\"runs\":{runs},\
         \"compile_encode_ns\":{compile_encode_ns},\"encode_ns\":null,\"verify_ns\":{verify_ns},\
         \"install_ns\":{},\"first_response_ns\":{first_response_ns},\
         \"steady_ns\":{},\"destroy_ns\":{},\
         \"image_bytes\":{image_bytes},\"live_bytes\":{live_bytes},\"peak_bytes\":{peak_bytes},\
         \"reserved_capacity_bytes\":{},\"ic_bytes\":{},\
         \"rss_kib\":{},\"pss_kib\":{},\"private_dirty_kib\":{}}}",
        median_ns(install_samples),
        median_ns(steady_samples),
        median_ns(destroy_samples),
        fmt_opt_u64(reserved_capacity),
        fmt_opt_u64(ic_bytes),
        fmt_opt_u64(rss),
        fmt_opt_u64(pss),
        fmt_opt_u64(dirty),
    );
    Ok(())
}
