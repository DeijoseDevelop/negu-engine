//! Estudio empírico de densidad multi-instancia (A5/AG3, evolución de `ADR-0018`):
//! escala `1, 10, 100, 1000` contextos en Nano, Core o Full midiendo proceso
//! vacío, contextos vacíos, imagen común compartida (`Arc<VerifiedModule>`) e
//! imágenes independientes (`load_nbc` por contexto), con RSS/PSS/`Private_Dirty`
//! desde `/proc/self/smaps_rollup`, liberación, segundo ciclo y parada preventiva.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use negu_engine::{Engine, HeapConfig, Nano, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    EmptyProc,
    Empty,
    Shared,
    Separate,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Prof {
    Nano,
    Core,
    Full,
}

impl Prof {
    fn as_str(self) -> &'static str {
        match self {
            Self::Nano => "nano",
            Self::Core => "core",
            Self::Full => "full",
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Smaps {
    rss_kib: u64,
    pss_kib: u64,
    private_dirty_kib: u64,
}

fn read_smaps_self() -> Option<Smaps> {
    let text = fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let mut s = Smaps::default();
    let mut got = 0u8;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(k) = parts.next() else {
            continue;
        };
        let Some(v) = parts.next().and_then(|n| n.parse::<u64>().ok()) else {
            continue;
        };
        match k {
            "Rss:" => {
                s.rss_kib = v;
                got |= 1;
            }
            "Pss:" => {
                s.pss_kib = v;
                got |= 2;
            }
            "Private_Dirty:" => {
                s.private_dirty_kib = v;
                got |= 4;
            }
            _ => {}
        }
    }
    (got == 7).then_some(s)
}

fn mem_available_ok() -> Result<bool, String> {
    let Ok(text) = fs::read_to_string("/proc/meminfo") else {
        return Ok(true);
    };
    let mut avail_kib = 0u64;
    let mut total_kib = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kib = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kib = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    let four_gib_kib = 4 * 1024 * 1024;
    let ok = avail_kib >= four_gib_kib && (total_kib == 0 || avail_kib * 5 >= total_kib);
    Ok(ok)
}

fn fmt_opt(v: Option<u64>) -> String {
    v.map_or_else(|| "null".into(), |n| n.to_string())
}

struct CycleResult {
    elapsed_ms: f64,
    avg_alloc_b: usize,
    avg_peak_b: usize,
    after_run: Option<Smaps>,
    after_gc: Option<Smaps>,
    after_drop: Option<Smaps>,
}

enum Inst {
    Nano(Nano),
    Ctx(negu_engine::VmContext),
}

fn val_i32(v: Option<&Value>) -> i32 {
    v.copied().and_then(|x| x.as_number()).unwrap_or(0.0) as i32
}

fn register_pure_host_fns_nano(nano: &mut Nano) -> Result<(), String> {
    nano.register_native(
        "print",
        1,
        Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
    )
    .map_err(|e| format!("{e:?}"))?;
    nano.register_native(
        "hostChecksum",
        2,
        Engine::make_host_callback(|_, _, args| {
            let a = val_i32(args.first());
            let b = val_i32(args.get(1));
            let h = a
                .wrapping_mul(31)
                .wrapping_add(b.wrapping_mul(17))
                .wrapping_add(a ^ b);
            Ok(Value::from_int32(h))
        }),
    )
    .map_err(|e| format!("{e:?}"))?;
    nano.register_native(
        "hostTransform",
        3,
        Engine::make_host_callback(|_, _, args| {
            let tag = val_i32(args.first());
            let val = val_i32(args.get(1));
            let w = val_i32(args.get(2));
            Ok(Value::from_int32(
                val.wrapping_mul(w.wrapping_add(1))
                    .wrapping_add(tag.wrapping_mul(13))
                    & 0x7fff_ffff,
            ))
        }),
    )
    .map_err(|e| format!("{e:?}"))
}

fn register_pure_host_fns_ctx(ctx: &mut negu_engine::VmContext) -> Result<(), String> {
    Engine::register_native(
        ctx,
        "print",
        1,
        Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
    )
    .map_err(|e| format!("{e:?}"))?;
    Engine::register_native(
        ctx,
        "hostChecksum",
        2,
        Engine::make_host_callback(|_, _, args| {
            let a = val_i32(args.first());
            let b = val_i32(args.get(1));
            let h = a
                .wrapping_mul(31)
                .wrapping_add(b.wrapping_mul(17))
                .wrapping_add(a ^ b);
            Ok(Value::from_int32(h))
        }),
    )
    .map_err(|e| format!("{e:?}"))?;
    Engine::register_native(
        ctx,
        "hostTransform",
        3,
        Engine::make_host_callback(|_, _, args| {
            let tag = val_i32(args.first());
            let val = val_i32(args.get(1));
            let w = val_i32(args.get(2));
            Ok(Value::from_int32(
                val.wrapping_mul(w.wrapping_add(1))
                    .wrapping_add(tag.wrapping_mul(13))
                    & 0x7fff_ffff,
            ))
        }),
    )
    .map_err(|e| format!("{e:?}"))
}

fn run_cycle(
    engine: &Engine,
    profile: Prof,
    mode: Mode,
    instances: usize,
    nbc: &[u8],
    shared: Option<&Arc<negu_engine::VerifiedModule>>,
    invoke_persistent: bool,
) -> Result<CycleResult, String> {
    let t0 = Instant::now();
    let mut items = Vec::with_capacity(instances);
    let mut total_alloc = 0usize;
    let mut total_peak = 0usize;

    for idx in 0..instances {
        if idx % 50 == 0 && !mem_available_ok()? {
            drop(items);
            return Err("ram_limit_reached".into());
        }
        let inst = match profile {
            Prof::Nano => {
                let mut nano =
                    Nano::new(50_000_000, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
                if mode == Mode::Shared || mode == Mode::Separate {
                    register_pure_host_fns_nano(&mut nano)?;
                    let module = match mode {
                        Mode::Shared => Arc::clone(shared.expect("shared module")),
                        Mode::Separate => engine.load_nbc(nbc).map_err(|e| format!("{e:?}"))?,
                        _ => unreachable!(),
                    };
                    let prog = nano.install_module(module).map_err(|e| format!("{e:?}"))?;
                    let _ = nano.invoke(prog).map_err(|e| format!("{e:?}"))?;
                    if invoke_persistent {
                        let _ = nano
                            .run_module(
                                engine
                                    .load_nbc(&compile_batch_call(engine)?)
                                    .map_err(|e| format!("{e:?}"))?,
                            )
                            .map_err(|e| format!("{e:?}"))?;
                    }
                }
                let d = nano.heap_diagnostics();
                total_alloc += d.allocated_bytes;
                total_peak += d.peak_bytes;
                Inst::Nano(nano)
            }
            Prof::Core | Prof::Full => {
                let mut ctx = engine.create_context().map_err(|e| format!("{e:?}"))?;
                if mode == Mode::Shared || mode == Mode::Separate {
                    register_pure_host_fns_ctx(&mut ctx)?;
                    let module = match mode {
                        Mode::Shared => Arc::clone(shared.expect("shared module")),
                        Mode::Separate => engine.load_nbc(nbc).map_err(|e| format!("{e:?}"))?,
                        _ => unreachable!(),
                    };
                    let _ = engine
                        .run_module(&mut ctx, module)
                        .map_err(|e| format!("{e:?}"))?;
                    if invoke_persistent {
                        let batch_mod = engine
                            .load_nbc(&compile_batch_call(engine)?)
                            .map_err(|e| format!("{e:?}"))?;
                        let _ = engine
                            .run_module(&mut ctx, batch_mod)
                            .map_err(|e| format!("{e:?}"))?;
                    }
                    let _ = engine
                        .poll_jobs(&mut ctx, 10_000)
                        .map_err(|e| format!("{e:?}"))?;
                }
                let st = ctx.heap_stats();
                total_alloc += st.allocated_bytes;
                total_peak += st.peak_bytes;
                Inst::Ctx(ctx)
            }
        };
        items.push(inst);
    }
    let after_run = read_smaps_self();
    for inst in &mut items {
        match inst {
            Inst::Nano(_n) => {
                #[cfg(feature = "fixed-handles")]
                {
                    let _ = _n.collect_garbage();
                }
            }
            Inst::Ctx(c) => {
                let _ = c.collect_garbage();
            }
        }
    }
    let after_gc = read_smaps_self();
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    drop(items);
    let after_drop = read_smaps_self();
    Ok(CycleResult {
        elapsed_ms,
        avg_alloc_b: total_alloc / instances.max(1),
        avg_peak_b: total_peak / instances.max(1),
        after_run,
        after_gc,
        after_drop,
    })
}

fn compile_batch_call(engine: &Engine) -> Result<Vec<u8>, String> {
    engine
        .compile_to_nbc_compact("if (typeof setup === 'function') setup(); if (typeof runBatch === 'function') runBatch(0);")
        .map_err(|e| format!("{e:?}"))
}

fn main() -> Result<(), String> {
    let base_smaps = read_smaps_self();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut instances: usize = 100;
    let mut workload = PathBuf::from("benchmarks/workloads/app-bundle.js");
    let mut mode = Mode::Shared;
    let mut profile = Prof::Core;
    let mut two_cycles = false;
    let mut invoke_persistent = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--instances" => {
                instances = args
                    .get(i + 1)
                    .ok_or("falta valor para --instances")?
                    .parse()
                    .map_err(|e| format!("--instances inválido: {e}"))?;
                i += 2;
            }
            "--workload" => {
                workload = PathBuf::from(args.get(i + 1).ok_or("falta ruta para --workload")?);
                i += 2;
            }
            "--mode" => {
                mode = match args.get(i + 1).ok_or("falta valor para --mode")?.as_str() {
                    "empty-proc" => Mode::EmptyProc,
                    "empty" => Mode::Empty,
                    "shared" => Mode::Shared,
                    "separate" => Mode::Separate,
                    other => return Err(format!("modo inválido: {other}")),
                };
                i += 2;
            }
            "--profile" => {
                profile = match args
                    .get(i + 1)
                    .ok_or("falta valor para --profile")?
                    .as_str()
                {
                    "nano" => Prof::Nano,
                    "core" => Prof::Core,
                    "full" => Prof::Full,
                    other => return Err(format!("perfil inválido: {other}")),
                };
                i += 2;
            }
            "--two-cycles" => {
                two_cycles = true;
                i += 1;
            }
            "--invoke-persistent" => {
                invoke_persistent = true;
                i += 1;
            }
            other => return Err(format!("argumento desconocido: {other}")),
        }
    }

    if mode == Mode::EmptyProc {
        println!(
            "{{\"engine\":\"negu\",\"profile\":\"{}\",\"mode\":\"empty-proc\",\"instances\":0,\"status\":\"ok\",\"base_rss_kib\":{},\"base_pss_kib\":{},\"base_private_dirty_kib\":{}}}",
            profile.as_str(),
            fmt_opt(base_smaps.map(|s| s.rss_kib)),
            fmt_opt(base_smaps.map(|s| s.pss_kib)),
            fmt_opt(base_smaps.map(|s| s.private_dirty_kib)),
        );
        return Ok(());
    }

    let mode_name = match mode {
        Mode::Empty => "empty",
        Mode::Shared => "shared",
        Mode::Separate => "separate",
        Mode::EmptyProc => "empty-proc",
    };

    if !mem_available_ok()? {
        println!(
            "{{\"engine\":\"negu\",\"profile\":\"{}\",\"mode\":\"{mode_name}\",\"instances\":{instances},\"status\":\"pending_ram_limit\"}}",
            profile.as_str()
        );
        return Ok(());
    }

    let engine = Engine::builder().instruction_budget(50_000_000).build();
    let (nbc, shared) = if mode == Mode::Empty {
        (Vec::new(), None)
    } else {
        let source = fs::read_to_string(&workload).map_err(|e| format!("{workload:?}: {e}"))?;
        let nbc = engine
            .compile_to_nbc_compact(&source)
            .map_err(|e| format!("{e:?}"))?;
        let shared = engine.load_nbc(&nbc).map_err(|e| format!("{e:?}"))?;
        (nbc, Some(shared))
    };

    let base_dirty = base_smaps.map(|s| s.private_dirty_kib);
    let base_pss = base_smaps.map(|s| s.pss_kib);
    let c1 = match run_cycle(
        &engine,
        profile,
        mode,
        instances,
        &nbc,
        shared.as_ref(),
        invoke_persistent,
    ) {
        Ok(v) => v,
        Err(e) if e == "ram_limit_reached" => {
            println!(
                "{{\"engine\":\"negu\",\"profile\":\"{}\",\"mode\":\"{mode_name}\",\"instances\":{instances},\"status\":\"pending_ram_limit\"}}",
                profile.as_str()
            );
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    let c2 = if two_cycles {
        Some(
            run_cycle(
                &engine,
                profile,
                mode,
                instances,
                &nbc,
                shared.as_ref(),
                invoke_persistent,
            )
            .map_err(|e| format!("cycle2: {e}"))?,
        )
    } else {
        None
    };

    let delta_dirty = |after: Option<Smaps>| -> Option<u64> {
        Some(after?.private_dirty_kib.saturating_sub(base_dirty?))
    };
    let delta_pss =
        |after: Option<Smaps>| -> Option<u64> { Some(after?.pss_kib.saturating_sub(base_pss?)) };
    let c2_json = match c2 {
        Some(c) => format!(
            ",\"cycle2_ms\":{:.3},\"cycle2_run_delta_dirty_kib\":{},\"cycle2_gc_delta_dirty_kib\":{},\"cycle2_drop_delta_dirty_kib\":{}",
            c.elapsed_ms,
            fmt_opt(delta_dirty(c.after_run)),
            fmt_opt(delta_dirty(c.after_gc)),
            fmt_opt(delta_dirty(c.after_drop)),
        ),
        None => String::new(),
    };
    let inc_dirty = delta_dirty(c1.after_gc)
        .map(|d| format!("{:.2}", d as f64 / instances.max(1) as f64))
        .unwrap_or_else(|| "null".into());
    println!(
        "{{\"engine\":\"negu\",\"profile\":\"{}\",\"mode\":\"{mode_name}\",\"instances\":{instances},\"status\":\"ok\",\"shared_image_bytes\":{},\"nbc_bytes\":{},\
         \"total_ms\":{:.3},\"avg_alloc_b\":{},\"avg_peak_b\":{},\
         \"base_rss_kib\":{},\"base_pss_kib\":{},\"base_private_dirty_kib\":{},\
         \"run_rss_kib\":{},\"run_pss_kib\":{},\"run_private_dirty_kib\":{},\
         \"gc_rss_kib\":{},\"gc_pss_kib\":{},\"gc_private_dirty_kib\":{},\
         \"drop_rss_kib\":{},\"drop_pss_kib\":{},\"drop_private_dirty_kib\":{},\
         \"gc_delta_dirty_kib\":{},\"gc_delta_pss_kib\":{},\"incremental_dirty_kib_per_ctx\":{}{c2_json}}}",
        profile.as_str(),
        nbc.len(),
        nbc.len(),
        c1.elapsed_ms,
        c1.avg_alloc_b,
        c1.avg_peak_b,
        fmt_opt(base_smaps.map(|s| s.rss_kib)),
        fmt_opt(base_pss),
        fmt_opt(base_dirty),
        fmt_opt(c1.after_run.map(|s| s.rss_kib)),
        fmt_opt(c1.after_run.map(|s| s.pss_kib)),
        fmt_opt(c1.after_run.map(|s| s.private_dirty_kib)),
        fmt_opt(c1.after_gc.map(|s| s.rss_kib)),
        fmt_opt(c1.after_gc.map(|s| s.pss_kib)),
        fmt_opt(c1.after_gc.map(|s| s.private_dirty_kib)),
        fmt_opt(c1.after_drop.map(|s| s.rss_kib)),
        fmt_opt(c1.after_drop.map(|s| s.pss_kib)),
        fmt_opt(c1.after_drop.map(|s| s.private_dirty_kib)),
        fmt_opt(delta_dirty(c1.after_gc)),
        fmt_opt(delta_pss(c1.after_gc)),
        inc_dirty,
    );
    Ok(())
}
