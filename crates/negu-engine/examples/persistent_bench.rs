//! Arnés simétrico para los programas persistentes de desarrollo (AG4).
//! Cero E/S dentro de los lotes cronometrados. Registra únicamente callbacks
//! puros (`hostChecksum`, `hostTransform`) y `print` no-op, mide primera
//! respuesta, mediana/p95/p99 por lote, trabajo/s, heap y `smaps_rollup`.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use negu_engine::{Engine, ExecutionTier, HeapConfig, Nano, Value};

fn read_smaps_self() -> (u64, u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/self/smaps_rollup") else {
        return (0, 0, 0);
    };
    let (mut rss, mut pss, mut dirty) = (0u64, 0u64, 0u64);
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(k), Some(v)) = (
            parts.next(),
            parts.next().and_then(|s| s.parse::<u64>().ok()),
        ) else {
            continue;
        };
        match k {
            "Rss:" => rss = v,
            "Pss:" => pss = v,
            "Private_Dirty:" => dirty = v,
            _ => {}
        }
    }
    (rss, pss, dirty)
}

fn pct(sorted: &[u128], p: f64) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) as f64 * p / 100.0).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn val_to_i32(v: Option<&Value>) -> i32 {
    v.copied().and_then(|x| x.as_number()).unwrap_or(0.0) as i32
}

fn host_checksum_val(args: &[Value]) -> Value {
    let a = val_to_i32(args.first());
    let b = val_to_i32(args.get(1));
    let h = a
        .wrapping_mul(31)
        .wrapping_add(b.wrapping_mul(17))
        .wrapping_add(a ^ b);
    Value::from_int32(h)
}

fn host_transform_val(args: &[Value]) -> Value {
    let tag = val_to_i32(args.first());
    let val = val_to_i32(args.get(1));
    let w = val_to_i32(args.get(2));
    Value::from_int32(
        val.wrapping_mul(w.wrapping_add(1))
            .wrapping_add(tag.wrapping_mul(13))
            & 0x7fff_ffff,
    )
}

fn main() -> Result<(), String> {
    let t_main = Instant::now();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut program = PathBuf::new();
    let mut profile = String::from("core");
    let mut tier_str = String::from("t1");
    let mut warmup: usize = 2;
    let mut batches: usize = 20;
    let mut work_units: f64 = 1.0;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--program" => {
                program = PathBuf::from(args.get(i + 1).ok_or("falta --program")?);
                i += 2;
            }
            "--profile" => {
                profile = args.get(i + 1).ok_or("falta --profile")?.clone();
                i += 2;
            }
            "--tier" => {
                tier_str = args.get(i + 1).ok_or("falta --tier")?.clone();
                i += 2;
            }
            "--warmup" => {
                warmup = args
                    .get(i + 1)
                    .ok_or("falta --warmup")?
                    .parse()
                    .map_err(|e| format!("--warmup inválido: {e}"))?;
                i += 2;
            }
            "--batches" => {
                batches = args
                    .get(i + 1)
                    .ok_or("falta --batches")?
                    .parse()
                    .map_err(|e| format!("--batches inválido: {e}"))?;
                i += 2;
            }
            "--work-units" => {
                work_units = args
                    .get(i + 1)
                    .ok_or("falta --work-units")?
                    .parse()
                    .map_err(|e| format!("--work-units inválido: {e}"))?;
                i += 2;
            }
            other => return Err(format!("opción desconocida: {other}")),
        }
    }
    if program.as_os_str().is_empty() || batches == 0 {
        return Err("uso: persistent_bench --program <ruta> --profile nano|core|full --tier t0|t1 --warmup W --batches B [--work-units U]".into());
    }
    let tier = match tier_str.as_str() {
        "t0" => ExecutionTier::T0,
        "t1" => ExecutionTier::T1,
        other => return Err(format!("tier inválido: {other}")),
    };
    let src = fs::read_to_string(&program).map_err(|e| format!("{program:?}: {e}"))?;
    let engine = Engine::builder()
        .instruction_budget(500_000_000)
        .execution_tier(tier)
        .build();
    let nbc = engine
        .compile_to_nbc_compact(&src)
        .map_err(|e| format!("{e:?}"))?;
    let prog_mod = engine.load_nbc(&nbc).map_err(|e| format!("{e:?}"))?;

    // Driver compilado fuera de la zona cronometrada.
    let mut driver_src =
        String::from("var __pb_acc = 0;\nif (typeof setup === 'function') setup();\n");
    let setup_mod = engine
        .load_nbc(
            &engine
                .compile_to_nbc_compact(&driver_src)
                .map_err(|e| format!("{e:?}"))?,
        )
        .map_err(|e| format!("{e:?}"))?;
    let mut batch_mods = Vec::with_capacity(warmup + batches);
    for b in 0..(warmup + batches) {
        driver_src = format!(
            "var __pb_r = runBatch({b}); if (typeof readBatchResult !== 'function') __pb_acc = (__pb_acc + __pb_r) | 0;"
        );
        batch_mods.push(
            engine
                .load_nbc(
                    &engine
                        .compile_to_nbc_compact(&driver_src)
                        .map_err(|e| format!("{e:?}"))?,
                )
                .map_err(|e| format!("{e:?}"))?,
        );
    }
    let read_mod = engine
        .load_nbc(
            &engine
                .compile_to_nbc_compact("if (typeof readBatchResult === 'function') __pb_acc = (__pb_acc + readBatchResult()) | 0; __pb_acc & 0x7fffffff;")
                .map_err(|e| format!("{e:?}"))?,
        )
        .map_err(|e| format!("{e:?}"))?;
    let verify_mod = engine
        .load_nbc(
            &engine
                .compile_to_nbc_compact(&format!(
                    "var __pb_final = __pb_acc & 0x7fffffff; (typeof verifyFinal === 'function' ? verifyFinal(__pb_final, {}) : 1) + ':' + __pb_final;",
                    warmup + batches
                ))
                .map_err(|e| format!("{e:?}"))?,
        )
        .map_err(|e| format!("{e:?}"))?;

    let mut batch_ns = Vec::with_capacity(batches);
    let (
        create_ns,
        install_ns,
        first_response_ns,
        live_after_create,
        live_after_install,
        peak_bytes,
        live_after_gc,
        oracle_str,
        total_ns,
        rss,
        pss,
        dirty,
    ) = if profile == "nano" {
        let t_c = Instant::now();
        let mut nano =
            Nano::new(500_000_000, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
        let create_ns = t_c.elapsed().as_nanos();
        let live_after_create = nano.heap_diagnostics().allocated_bytes;
        nano.register_native(
            "print",
            1,
            Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
        )
        .map_err(|e| format!("{e:?}"))?;
        nano.register_native(
            "hostChecksum",
            2,
            Engine::make_host_callback(|_, _, args| Ok(host_checksum_val(args))),
        )
        .map_err(|e| format!("{e:?}"))?;
        nano.register_native(
            "hostTransform",
            3,
            Engine::make_host_callback(|_, _, args| Ok(host_transform_val(args))),
        )
        .map_err(|e| format!("{e:?}"))?;

        let t_i = Instant::now();
        let _ = nano
            .run_module(Arc::clone(&prog_mod))
            .map_err(|e| format!("{e:?}"))?;
        let _ = nano
            .run_module(Arc::clone(&setup_mod))
            .map_err(|e| format!("{e:?}"))?;
        let install_ns = t_i.elapsed().as_nanos();
        let live_after_install = nano.heap_diagnostics().allocated_bytes;

        let mut first_response_ns = 0u128;
        for (idx, bm) in batch_mods.iter().enumerate() {
            let t_b = Instant::now();
            let _ = nano
                .run_module(Arc::clone(bm))
                .map_err(|e| format!("{e:?}"))?;
            let _ = nano
                .run_module(Arc::clone(&read_mod))
                .map_err(|e| format!("{e:?}"))?;
            let dt = t_b.elapsed().as_nanos();
            if idx == 0 {
                first_response_ns = install_ns + dt;
            }
            if idx >= warmup {
                batch_ns.push(dt);
            }
        }
        let total_ns = t_main.elapsed().as_nanos();
        let v = nano.run_module(verify_mod).map_err(|e| format!("{e:?}"))?;
        let oracle = nano.format_value(v);
        let peak_bytes = nano.heap_diagnostics().peak_bytes;
        #[cfg(feature = "fixed-handles")]
        let _ = nano.collect_garbage();
        let live_after_gc = nano.heap_diagnostics().allocated_bytes;
        let (rss, pss, dirty) = read_smaps_self();
        (
            create_ns,
            install_ns,
            first_response_ns,
            live_after_create,
            live_after_install,
            peak_bytes,
            live_after_gc,
            oracle,
            total_ns,
            rss,
            pss,
            dirty,
        )
    } else {
        let t_c = Instant::now();
        let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
        let create_ns = t_c.elapsed().as_nanos();
        let live_after_create = ctx.heap_diagnostics().allocated_bytes;
        Engine::register_native(
            &mut ctx,
            "print",
            1,
            Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
        )
        .map_err(|e| format!("{e:?}"))?;
        Engine::register_native(
            &mut ctx,
            "hostChecksum",
            2,
            Engine::make_host_callback(|_, _, args| Ok(host_checksum_val(args))),
        )
        .map_err(|e| format!("{e:?}"))?;
        Engine::register_native(
            &mut ctx,
            "hostTransform",
            3,
            Engine::make_host_callback(|_, _, args| Ok(host_transform_val(args))),
        )
        .map_err(|e| format!("{e:?}"))?;

        let t_i = Instant::now();
        let _ = engine
            .run_module(&mut ctx, Arc::clone(&prog_mod))
            .map_err(|e| format!("{e:?}"))?;
        let _ = engine
            .run_module(&mut ctx, Arc::clone(&setup_mod))
            .map_err(|e| format!("{e:?}"))?;
        let _ = engine
            .poll_jobs(&mut ctx, 65_536)
            .map_err(|e| format!("{e:?}"))?;
        let install_ns = t_i.elapsed().as_nanos();
        let live_after_install = ctx.heap_diagnostics().allocated_bytes;

        let mut first_response_ns = 0u128;
        for (idx, bm) in batch_mods.iter().enumerate() {
            let t_b = Instant::now();
            let _ = engine
                .run_module(&mut ctx, Arc::clone(bm))
                .map_err(|e| format!("{e:?}"))?;
            let _ = engine
                .poll_jobs(&mut ctx, 65_536)
                .map_err(|e| format!("{e:?}"))?;
            let _ = engine
                .run_module(&mut ctx, Arc::clone(&read_mod))
                .map_err(|e| format!("{e:?}"))?;
            let dt = t_b.elapsed().as_nanos();
            if idx == 0 {
                first_response_ns = install_ns + dt;
            }
            if idx >= warmup {
                batch_ns.push(dt);
            }
        }
        let total_ns = t_main.elapsed().as_nanos();
        let v = engine
            .run_module(&mut ctx, verify_mod)
            .map_err(|e| format!("{e:?}"))?;
        let oracle = ctx.format_value(v);
        let peak_bytes = ctx.heap_diagnostics().peak_bytes;
        let _ = ctx.collect_garbage();
        let live_after_gc = ctx.heap_diagnostics().allocated_bytes;
        let (rss, pss, dirty) = read_smaps_self();
        (
            create_ns,
            install_ns,
            first_response_ns,
            live_after_create,
            live_after_install,
            peak_bytes,
            live_after_gc,
            oracle,
            total_ns,
            rss,
            pss,
            dirty,
        )
    };

    batch_ns.sort_unstable();
    let med_ns = pct(&batch_ns, 50.0);
    let p95_ns = pct(&batch_ns, 95.0);
    let p99_ns = pct(&batch_ns, 99.0);
    let throughput = if med_ns > 0 {
        work_units / (med_ns as f64 / 1e9)
    } else {
        0.0
    };
    let ok = oracle_str.starts_with("1:");
    let stem = program
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");
    println!(
        "{{\"engine\":\"negu\",\"profile\":\"{profile}\",\"tier\":\"{tier_str}\",\"program\":\"{stem}\",\
         \"warmup\":{warmup},\"batches\":{batches},\"work_units_per_batch\":{work_units},\
         \"create_ns\":{create_ns},\"install_ns\":{install_ns},\"first_response_ns\":{first_response_ns},\
         \"batch_median_ns\":{med_ns},\"batch_p95_ns\":{p95_ns},\"batch_p99_ns\":{p99_ns},\
         \"throughput_ops_s\":{throughput:.2},\"total_ns\":{total_ns},\
         \"image_bytes\":{},\"live_after_create_bytes\":{live_after_create},\
         \"live_after_install_bytes\":{live_after_install},\"peak_bytes\":{peak_bytes},\
         \"live_after_gc_bytes\":{live_after_gc},\
         \"rss_kib\":{rss},\"pss_kib\":{pss},\"private_dirty_kib\":{dirty},\
         \"oracle\":\"{oracle_str}\",\"ok\":{ok}}}",
        nbc.len()
    );
    if !ok {
        return Err(format!("oráculo inválido para {stem}: {oracle_str}"));
    }
    Ok(())
}
