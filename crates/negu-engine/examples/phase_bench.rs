//! Medición separada de fases del ciclo de vida en el propio proceso host (A2/AG3).
//! Separa lectura, compilación/codificación, verificación, creación de contexto,
//! registro de host, instalación, primera respuesta, ejecución estable, drenado
//! de trabajos y destrucción, junto con memoria privada y calibración de bytes.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use negu_engine::{
    CompileOptions, DEFAULT_IC_BUDGET_BYTES, Engine, ExecutionTier, HeapConfig, Nano, Value,
};

fn read_cpu_ns() -> (Option<u64>, &'static str) {
    if let Ok(text) = fs::read_to_string("/proc/self/schedstat")
        && let Some(first) = text.split_whitespace().next()
        && let Ok(ns) = first.parse::<u64>()
    {
        return (Some(ns), "schedstat_ns");
    }
    if let Ok(text) = fs::read_to_string("/proc/self/stat")
        && let Some(pos) = text.rfind(')')
    {
        let fields: Vec<&str> = text[pos + 1..].split_whitespace().collect();
        if fields.len() > 12
            && let (Ok(utime), Ok(stime)) = (fields[11].parse::<u64>(), fields[12].parse::<u64>())
        {
            return (
                Some(utime.saturating_add(stime).saturating_mul(10_000_000)),
                "stat_jiffies_est",
            );
        }
    }
    (None, "unavailable")
}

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

fn run_calibration(profile: &str, tier: ExecutionTier) -> Result<(), String> {
    // Traza determinista de calibración (bytes exactos):
    // 1) reservar A=262144, B=524288, C=1048576  (vivos = 1835008)
    // 2) liberar B + GC                           (vivos = 1310720)
    // 3) reservar D=2097152                       (vivos = 3407872 = pico teórico neto)
    // 4) liberar A, C, D + GC                     (vivos vuelve a base)
    const A: usize = 262_144;
    const C: usize = 1_048_576;
    const D: usize = 2_097_152;
    let expected_peak_delta = (A + C + D) as f64;
    let engine = Engine::builder()
        .instruction_budget(200_000_000)
        .execution_tier(tier)
        .build();
    let m1 = engine.load_nbc(
        &negu_compiler::compile_with_metrics(
            "var _a = new ArrayBuffer(262144); var _b = new ArrayBuffer(524288); var _c = new ArrayBuffer(1048576);",
            CompileOptions { emit_debug: false },
            false,
        )
        .map_err(|e| format!("{e:?}"))?
        .0,
    ).map_err(|e| format!("{e:?}"))?;
    let m2 = engine
        .load_nbc(
            &negu_compiler::compile_with_metrics(
                "_b = null;",
                CompileOptions { emit_debug: false },
                false,
            )
            .map_err(|e| format!("{e:?}"))?
            .0,
        )
        .map_err(|e| format!("{e:?}"))?;
    let m3 = engine
        .load_nbc(
            &negu_compiler::compile_with_metrics(
                "var _d = new ArrayBuffer(2097152);",
                CompileOptions { emit_debug: false },
                false,
            )
            .map_err(|e| format!("{e:?}"))?
            .0,
        )
        .map_err(|e| format!("{e:?}"))?;
    let m4 = engine
        .load_nbc(
            &negu_compiler::compile_with_metrics(
                "_a = null; _c = null; _d = null;",
                CompileOptions { emit_debug: false },
                false,
            )
            .map_err(|e| format!("{e:?}"))?
            .0,
        )
        .map_err(|e| format!("{e:?}"))?;

    let (base_alloc, base_peak, after_abc, after_free_b, after_d, peak_after_d, after_all_free) =
        if profile == "nano" {
            let mut nano =
                Nano::new(200_000_000, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
            #[cfg(feature = "fixed-handles")]
            let _ = nano.collect_garbage();
            let d0 = nano.heap_diagnostics();
            nano.run_module(m1).map_err(|e| format!("{e:?}"))?;
            #[cfg(feature = "fixed-handles")]
            let _ = nano.collect_garbage();
            let d1 = nano.heap_diagnostics();
            nano.run_module(m2).map_err(|e| format!("{e:?}"))?;
            #[cfg(feature = "fixed-handles")]
            let _ = nano.collect_garbage();
            let d2 = nano.heap_diagnostics();
            nano.run_module(m3).map_err(|e| format!("{e:?}"))?;
            let d3 = nano.heap_diagnostics();
            nano.run_module(m4).map_err(|e| format!("{e:?}"))?;
            #[cfg(feature = "fixed-handles")]
            let _ = nano.collect_garbage();
            let d4 = nano.heap_diagnostics();
            (
                d0.allocated_bytes,
                d0.peak_bytes,
                d1.allocated_bytes,
                d2.allocated_bytes,
                d3.allocated_bytes,
                d3.peak_bytes,
                d4.allocated_bytes,
            )
        } else {
            let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
            let _ = ctx.collect_garbage();
            let d0 = ctx.heap_diagnostics();
            engine
                .run_module(&mut ctx, m1)
                .map_err(|e| format!("{e:?}"))?;
            let _ = ctx.collect_garbage();
            let d1 = ctx.heap_diagnostics();
            engine
                .run_module(&mut ctx, m2)
                .map_err(|e| format!("{e:?}"))?;
            let _ = ctx.collect_garbage();
            let d2 = ctx.heap_diagnostics();
            engine
                .run_module(&mut ctx, m3)
                .map_err(|e| format!("{e:?}"))?;
            let d3 = ctx.heap_diagnostics();
            engine
                .run_module(&mut ctx, m4)
                .map_err(|e| format!("{e:?}"))?;
            let _ = ctx.collect_garbage();
            let d4 = ctx.heap_diagnostics();
            (
                d0.allocated_bytes,
                d0.peak_bytes,
                d1.allocated_bytes,
                d2.allocated_bytes,
                d3.allocated_bytes,
                d3.peak_bytes,
                d4.allocated_bytes,
            )
        };

    let measured_live_delta = after_d.saturating_sub(base_alloc);
    let measured_peak_delta = peak_after_d.saturating_sub(base_peak.max(base_alloc));
    let rel_error_pct =
        ((measured_peak_delta as f64 - expected_peak_delta).abs() / expected_peak_delta) * 100.0;
    let freed_b_delta = after_abc.saturating_sub(after_free_b);
    let returned_delta = after_all_free.saturating_sub(base_alloc);
    let pass = rel_error_pct <= 1.0;
    println!(
        "{{\"engine\":\"negu\",\"profile\":\"{profile}\",\"mode\":\"js_arraybuffer\",\
         \"base_alloc_bytes\":{base_alloc},\"base_peak_bytes\":{base_peak},\
         \"after_abc_bytes\":{after_abc},\"after_free_b_bytes\":{after_free_b},\
         \"freed_b_delta_bytes\":{freed_b_delta},\"after_d_bytes\":{after_d},\
         \"peak_after_d_bytes\":{peak_after_d},\"after_all_free_bytes\":{after_all_free},\
         \"returned_delta_bytes\":{returned_delta},\
         \"expected_peak_delta_bytes\":{expected_peak_delta:.0},\
         \"measured_live_delta_bytes\":{measured_live_delta},\
         \"measured_peak_delta_bytes\":{measured_peak_delta},\
         \"rel_error_pct\":{rel_error_pct:.6},\"pass\":{pass}}}"
    );
    if !pass {
        return Err(format!(
            "calibración fallida: error relativo {rel_error_pct:.4}% > 1.0%"
        ));
    }
    Ok(())
}

fn run_single_shot(
    profile: &str,
    tier_str: &str,
    tier: ExecutionTier,
    nbc_path: PathBuf,
    t_main: Instant,
) -> Result<(), String> {
    let t_read = Instant::now();
    let nbc_bytes = fs::read(&nbc_path).map_err(|e| format!("{nbc_path:?}: {e}"))?;
    let read_file_ns = t_read.elapsed().as_nanos();
    let input_bytes = nbc_bytes.len();

    let engine = Engine::builder()
        .instruction_budget(200_000_000)
        .execution_tier(tier)
        .build();

    let t_ver = Instant::now();
    let verified = engine.load_nbc(&nbc_bytes).map_err(|e| format!("{e:?}"))?;
    let verify_ns = t_ver.elapsed().as_nanos();
    drop(nbc_bytes);

    let (context_create_ns, register_host_ns, run_ns, poll_jobs_ns, destroy_ns) =
        if profile == "nano" {
            let t_ctx = Instant::now();
            let mut nano =
                Nano::new(200_000_000, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
            let ctx_ns = t_ctx.elapsed().as_nanos();

            let t_reg = Instant::now();
            nano.register_native(
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let reg_ns = t_reg.elapsed().as_nanos();

            let t_run = Instant::now();
            let _ = nano
                .run_module(Arc::clone(&verified))
                .map_err(|e| format!("{e:?}"))?;
            let run_ns = t_run.elapsed().as_nanos();

            let t_drop = Instant::now();
            drop(nano);
            drop(verified);
            let drop_ns = t_drop.elapsed().as_nanos();
            (ctx_ns, reg_ns, run_ns, 0u128, drop_ns)
        } else {
            let t_ctx = Instant::now();
            let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
            let ctx_ns = t_ctx.elapsed().as_nanos();

            let t_reg = Instant::now();
            Engine::register_native(
                &mut ctx,
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let reg_ns = t_reg.elapsed().as_nanos();

            let t_run = Instant::now();
            let _ = engine
                .run_module(&mut ctx, Arc::clone(&verified))
                .map_err(|e| format!("{e:?}"))?;
            let run_ns = t_run.elapsed().as_nanos();

            let t_poll = Instant::now();
            let _ = engine
                .poll_jobs(&mut ctx, 65_536)
                .map_err(|e| format!("{e:?}"))?;
            let poll_ns = t_poll.elapsed().as_nanos();

            let t_drop = Instant::now();
            drop(ctx);
            drop(verified);
            let drop_ns = t_drop.elapsed().as_nanos();
            (ctx_ns, reg_ns, run_ns, poll_ns, drop_ns)
        };

    let phases_sum_ns = read_file_ns
        + verify_ns
        + context_create_ns
        + register_host_ns
        + run_ns
        + poll_jobs_ns
        + destroy_ns;
    let main_total_ns = t_main.elapsed().as_nanos();
    println!(
        "{{\"engine\":\"negu\",\"profile\":\"{profile}\",\"tier\":\"{tier_str}\",\
         \"input_bytes\":{input_bytes},\"read_file_ns\":{read_file_ns},\
         \"verify_ns\":{verify_ns},\"context_create_ns\":{context_create_ns},\
         \"register_host_ns\":{register_host_ns},\"run_ns\":{run_ns},\
         \"poll_jobs_ns\":{poll_jobs_ns},\"destroy_ns\":{destroy_ns},\
         \"phases_sum_ns\":{phases_sum_ns},\"main_total_ns\":{main_total_ns}}}"
    );
    Ok(())
}

fn main() -> Result<(), String> {
    let t_main = Instant::now();
    if env::args_os().nth(1).is_some_and(|a| a == "--noop") {
        return Ok(());
    }
    let args: Vec<String> = env::args().skip(1).collect();
    let mut workload = String::from("startup");
    let mut file_override: Option<PathBuf> = None;
    let mut nbc_override: Option<PathBuf> = None;
    let mut tier_str = String::from("t1");
    let mut profile = String::from("core");
    let mut runs: usize = 5;
    let mut calibrate = false;
    let mut single_shot = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--workload" => {
                workload = args.get(i + 1).ok_or("falta --workload")?.clone();
                i += 2;
            }
            "--file" => {
                file_override = Some(PathBuf::from(args.get(i + 1).ok_or("falta --file")?));
                i += 2;
            }
            "--nbc" => {
                nbc_override = Some(PathBuf::from(args.get(i + 1).ok_or("falta --nbc")?));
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
            "--calibrate" => {
                calibrate = true;
                i += 1;
            }
            "--single-shot" => {
                single_shot = true;
                i += 1;
            }
            other => return Err(format!("opción desconocida: {other}")),
        }
    }
    let tier = match tier_str.as_str() {
        "t0" => ExecutionTier::T0,
        "t1" => ExecutionTier::T1,
        other => return Err(format!("tier inválido: {other}")),
    };
    if calibrate {
        return run_calibration(&profile, tier);
    }
    if single_shot {
        let nbc_path = nbc_override.ok_or("--single-shot requiere --nbc")?;
        return run_single_shot(&profile, &tier_str, tier, nbc_path, t_main);
    }

    let path = file_override
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("benchmarks/workloads/{workload}.js")));
    let label = if let Some(ref p) = file_override {
        p.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom")
            .to_string()
    } else {
        workload.clone()
    };

    let t_read = Instant::now();
    let src = fs::read_to_string(&path).map_err(|e| format!("{path:?}: {e}"))?;
    let read_file_ns = t_read.elapsed().as_nanos();

    let engine = Engine::builder()
        .instruction_budget(200_000_000)
        .execution_tier(tier)
        .build();

    let t_ce = Instant::now();
    let (nbc, c_metrics) =
        negu_compiler::compile_with_metrics(&src, CompileOptions { emit_debug: false }, false)
            .map_err(|e| format!("{e:?}"))?;
    let compile_encode_ns = t_ce.elapsed().as_nanos();
    let image_bytes = nbc.len();

    let t_ver = Instant::now();
    let verified = engine.load_nbc(&nbc).map_err(|e| format!("{e:?}"))?;
    let verify_ns = t_ver.elapsed().as_nanos();

    let mut context_create_samples = Vec::new();
    let mut register_host_samples = Vec::new();
    let mut install_samples = Vec::new();
    let mut steady_samples = Vec::new();
    let mut cpu_samples = Vec::new();
    let mut poll_samples = Vec::new();
    let mut destroy_samples = Vec::new();
    let mut cpu_source = "unavailable";
    let mut first_response_ns = 0u128;
    let mut main_total_ns = 0u128;
    let mut live_after_create = 0usize;
    let mut live_bytes = 0usize;
    let mut peak_bytes = 0usize;
    let mut live_after_gc = 0usize;
    let mut smaps_after = None;
    let mut reserved_capacity: Option<u64> = None;
    let ic_bytes: Option<u64> = if profile == "nano" || tier == ExecutionTier::T0 {
        Some(0)
    } else {
        Some(DEFAULT_IC_BUDGET_BYTES as u64)
    };

    for r in 0..runs {
        if profile == "nano" {
            let t_ctx = Instant::now();
            let mut nano =
                Nano::new(200_000_000, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
            let ctx_ns = t_ctx.elapsed().as_nanos();
            if r == 0 {
                live_after_create = nano.heap_diagnostics().allocated_bytes;
            }
            let t_reg = Instant::now();
            nano.register_native(
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let reg_ns = t_reg.elapsed().as_nanos();

            let (cpu0, src_tag) = read_cpu_ns();
            cpu_source = src_tag;
            let t_run = Instant::now();
            let _ = nano
                .run_module(Arc::clone(&verified))
                .map_err(|e| format!("{e:?}"))?;
            let run_ns = t_run.elapsed().as_nanos();
            let (cpu1, _) = read_cpu_ns();
            if let (Some(a), Some(b)) = (cpu0, cpu1) {
                cpu_samples.push(b.saturating_sub(a) as u128);
            }
            poll_samples.push(0);
            if r == 0 {
                first_response_ns = run_ns;
                main_total_ns = t_main.elapsed().as_nanos();
                let diag = nano.heap_diagnostics();
                live_bytes = diag.allocated_bytes;
                peak_bytes = diag.peak_bytes;
                #[cfg(feature = "fixed-handles")]
                let _ = nano.collect_garbage();
                live_after_gc = nano.heap_diagnostics().allocated_bytes;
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
            context_create_samples.push(ctx_ns);
            register_host_samples.push(reg_ns);
            install_samples.push(ctx_ns + reg_ns);
            steady_samples.push(run_ns);
            destroy_samples.push(drop_ns);
        } else {
            let t_ctx = Instant::now();
            let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
            let ctx_ns = t_ctx.elapsed().as_nanos();
            if r == 0 {
                live_after_create = ctx.heap_diagnostics().allocated_bytes;
            }
            let t_reg = Instant::now();
            Engine::register_native(
                &mut ctx,
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let reg_ns = t_reg.elapsed().as_nanos();

            let (cpu0, src_tag) = read_cpu_ns();
            cpu_source = src_tag;
            let t_run = Instant::now();
            let _ = engine
                .run_module(&mut ctx, Arc::clone(&verified))
                .map_err(|e| format!("{e:?}"))?;
            let run_ns = t_run.elapsed().as_nanos();
            let t_poll = Instant::now();
            let _ = engine.poll_jobs(&mut ctx, 10_000);
            let poll_ns = t_poll.elapsed().as_nanos();
            let (cpu1, _) = read_cpu_ns();
            if let (Some(a), Some(b)) = (cpu0, cpu1) {
                cpu_samples.push(b.saturating_sub(a) as u128);
            }
            poll_samples.push(poll_ns);
            if r == 0 {
                first_response_ns = run_ns + poll_ns;
                main_total_ns = t_main.elapsed().as_nanos();
                let diag = ctx.heap_diagnostics();
                live_bytes = diag.allocated_bytes;
                peak_bytes = diag.peak_bytes;
                let _ = ctx.collect_garbage();
                live_after_gc = ctx.heap_diagnostics().allocated_bytes;
                smaps_after = read_smaps_self();
            }
            let t_drop = Instant::now();
            drop(ctx);
            let drop_ns = t_drop.elapsed().as_nanos();
            context_create_samples.push(ctx_ns);
            register_host_samples.push(reg_ns);
            install_samples.push(ctx_ns + reg_ns);
            steady_samples.push(run_ns);
            destroy_samples.push(drop_ns);
        }
    }

    // Reutilización en una misma instancia (se instala una vez).
    let mut same_ok = true;
    let mut same_wall = Vec::with_capacity(runs);
    let mut same_cpu = Vec::with_capacity(runs);
    if profile == "nano" {
        let mut nano =
            Nano::new(200_000_000, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
        nano.register_native(
            "print",
            1,
            Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
        )
        .map_err(|e| format!("{e:?}"))?;
        if let Ok(prog) = nano.install_module(Arc::clone(&verified)) {
            for _ in 0..runs {
                let (c0, _) = read_cpu_ns();
                let t0 = Instant::now();
                if nano.invoke(prog).is_err() {
                    same_ok = false;
                    break;
                }
                let dt = t0.elapsed().as_nanos();
                let (c1, _) = read_cpu_ns();
                same_wall.push(dt);
                if let (Some(a), Some(b)) = (c0, c1) {
                    same_cpu.push(b.saturating_sub(a) as u128);
                }
            }
            let _ = nano.uninstall(prog);
        } else {
            same_ok = false;
        }
    } else {
        let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
        Engine::register_native(
            &mut ctx,
            "print",
            1,
            Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
        )
        .map_err(|e| format!("{e:?}"))?;
        if let Ok(prog) = engine.install_module(&mut ctx, Arc::clone(&verified)) {
            for _ in 0..runs {
                let (c0, _) = read_cpu_ns();
                let t0 = Instant::now();
                if engine.invoke(&mut ctx, prog).is_err() {
                    same_ok = false;
                    break;
                }
                let _ = engine.poll_jobs(&mut ctx, 10_000);
                let dt = t0.elapsed().as_nanos();
                let (c1, _) = read_cpu_ns();
                same_wall.push(dt);
                if let (Some(a), Some(b)) = (c0, c1) {
                    same_cpu.push(b.saturating_sub(a) as u128);
                }
            }
            let _ = engine.uninstall(&mut ctx, prog);
        } else {
            same_ok = false;
        }
    }

    let (rss, pss, dirty) = match smaps_after {
        Some(s) => (Some(s.rss_kib), Some(s.pss_kib), Some(s.private_dirty_kib)),
        None => (None, None, None),
    };
    let cpu_med = if cpu_samples.is_empty() {
        "null".to_string()
    } else {
        median_ns(cpu_samples).to_string()
    };
    let same_wall_med = if same_ok && !same_wall.is_empty() {
        median_ns(same_wall).to_string()
    } else {
        "null".to_string()
    };
    let same_cpu_med = if same_ok && !same_cpu.is_empty() {
        median_ns(same_cpu).to_string()
    } else {
        "null".to_string()
    };
    println!(
        "{{\"workload\":\"{label}\",\"profile\":\"{profile}\",\"tier\":\"{tier_str}\",\"runs\":{runs},\
         \"read_file_ns\":{read_file_ns},\"compile_encode_ns\":{compile_encode_ns},\
         \"compile_parse_ns\":{},\"compile_hir_ns\":{},\"compile_codegen_ns\":{},\"encode_ns\":null,\
         \"verify_ns\":{verify_ns},\"context_create_ns\":{},\"register_host_ns\":{},\
         \"install_ns\":{},\"first_response_ns\":{first_response_ns},\
         \"steady_ns\":{},\"poll_jobs_ns\":{},\"main_total_ns\":{main_total_ns},\
         \"cpu_ns\":{cpu_med},\"cpu_source\":\"{cpu_source}\",\
         \"same_instance_ok\":{same_ok},\"same_instance_steady_ns\":{same_wall_med},\"same_instance_cpu_ns\":{same_cpu_med},\
         \"destroy_ns\":{},\
         \"image_bytes\":{image_bytes},\"live_after_create_bytes\":{live_after_create},\
         \"live_bytes\":{live_bytes},\"peak_bytes\":{peak_bytes},\"live_after_gc_bytes\":{live_after_gc},\
         \"reserved_capacity_bytes\":{},\"ic_bytes\":{},\
         \"rss_kib\":{},\"pss_kib\":{},\"private_dirty_kib\":{}}}",
        c_metrics.parse_ns,
        c_metrics.hir_ns,
        c_metrics.codegen_ns,
        median_ns(context_create_samples),
        median_ns(register_host_samples),
        median_ns(install_samples),
        median_ns(steady_samples),
        median_ns(poll_samples),
        median_ns(destroy_samples),
        fmt_opt_u64(reserved_capacity),
        fmt_opt_u64(ic_bytes),
        fmt_opt_u64(rss),
        fmt_opt_u64(pss),
        fmt_opt_u64(dirty),
    );
    Ok(())
}
