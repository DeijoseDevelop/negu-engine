//! Microbenchmark `J1` (`ADR-0078`): mide el coste en reposo y con herramientas
//! activas de `Full` frente a `Core` en `T0` y `T1` por separado.

use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

use negu_engine::{Engine, ExecutionTier, GcCycleStats, Observer, Value};

const WORKLOADS: &[&str] = &["fibonacci", "arithmetic-loop", "richards", "object-shapes"];
const WARMUP: usize = 2;
const RUNS: usize = 7;
const BUDGET: usize = 500_000_000;

struct BenchObserver {
    samples: u64,
    gc_cycles: u64,
}

impl Observer for BenchObserver {
    fn on_gc_cycle(&mut self, stats: GcCycleStats) {
        self.gc_cycles += 1;
        black_box(stats.reclaimed_bytes);
    }

    fn on_sample(&mut self, mod_id: u32, fn_idx: u32, pc: usize) {
        self.samples += 1;
        black_box((mod_id, fn_idx, pc));
    }
}

struct Stats {
    median_ms: f64,
    p95_ms: f64,
    min_ms: f64,
}

fn summarize(samples: &mut [f64]) -> Stats {
    samples.sort_by(|a, b| a.total_cmp(b));
    let n = samples.len();
    let median_ms = if n % 2 == 1 {
        samples[n / 2]
    } else {
        0.5 * (samples[n / 2 - 1] + samples[n / 2])
    };
    let p95_idx = ((n * 95).div_ceil(100)).saturating_sub(1).min(n - 1);
    Stats {
        median_ms,
        p95_ms: samples[p95_idx],
        min_ms: samples[0],
    }
}

fn run_mode(
    engine: &Engine,
    module: &std::sync::Arc<negu_engine::VerifiedModule>,
    mode: &str,
) -> f64 {
    let mut ctx = engine.create_context().expect("context");
    Engine::register_native(
        &mut ctx,
        "print",
        1,
        Engine::make_host_callback(|_, _, args| {
            black_box(args);
            Ok(Value::UNDEFINED)
        }),
    )
    .expect("print");
    match mode {
        "core_idle" | "full_idle" => {}
        "full_sampling" => {
            ctx.set_observer(
                Box::new(BenchObserver {
                    samples: 0,
                    gc_cycles: 0,
                }),
                256,
            );
        }
        "full_gc_trace" => {
            ctx.set_observer(
                Box::new(BenchObserver {
                    samples: 0,
                    gc_cycles: 0,
                }),
                0,
            );
        }
        #[cfg(feature = "full")]
        "full_maps_loaded" => {
            let map = negu_engine::SourceMap::parse(
                r#"{"version":3,"sources":["workload.js"],"names":[],"mappings":"AAAA"}"#,
            )
            .expect("source map");
            ctx.attach_source_map(0, map);
            ctx.attach_debug_locals(0, negu_engine::DebugLocalInfo::default());
        }
        #[cfg(feature = "full")]
        "full_debug_hook" => {
            ctx.set_debug_hook(|frame| {
                black_box((frame.function, frame.pc));
                std::ops::ControlFlow::Continue(())
            });
        }
        other => panic!("modo desconocido: {other}"),
    }
    let t0 = Instant::now();
    let v = engine.run_module(&mut ctx, module.clone()).expect("run");
    let dt = t0.elapsed().as_secs_f64() * 1000.0;
    black_box(v);
    dt
}

fn main() {
    let mut images: Option<PathBuf> = None;
    let mut t1_only = false;
    let mut json_out: Option<PathBuf> = None;
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--t1" {
            t1_only = true;
            i += 1;
        } else if args[i] == "--images" {
            images = Some(PathBuf::from(args.get(i + 1).expect("ruta para --images")));
            i += 2;
        } else if args[i] == "--json" {
            json_out = Some(PathBuf::from(args.get(i + 1).expect("ruta para --json")));
            i += 2;
        } else {
            panic!("argumento desconocido: {}", args[i]);
        }
    }

    let profile = if cfg!(feature = "full") {
        "full"
    } else {
        "core"
    };
    let modes: &[&str] = if cfg!(feature = "full") {
        &[
            "full_idle",
            "full_maps_loaded",
            "full_sampling",
            "full_gc_trace",
            "full_debug_hook",
        ]
    } else {
        &["core_idle"]
    };

    let compiler = Engine::new(BUDGET);
    let mut rows = Vec::new();

    for &workload in WORKLOADS {
        let path = format!("benchmarks/workloads/{workload}.js");
        let src = fs::read_to_string(&path).unwrap_or_else(|e| panic!("leer {path}: {e}"));
        let nbc = compiler.compile_to_nbc(&src).expect("compile");
        if let Some(dir) = &images {
            fs::create_dir_all(dir).expect("directorio de imágenes");
            let path = dir.join(format!("{workload}.nbc"));
            if path.exists() {
                assert_eq!(
                    fs::read(path).expect("imagen"),
                    nbc,
                    "imagen distinta en {workload}"
                );
            } else {
                fs::write(path, &nbc).expect("imagen");
            }
        }
        let module = compiler.load_nbc(&nbc).expect("load_nbc");
        for (tier_name, tier) in [("t0", ExecutionTier::T0), ("t1", ExecutionTier::T1)] {
            if t1_only && tier_name != "t1" {
                continue;
            }
            let engine = Engine::builder()
                .instruction_budget(BUDGET)
                .execution_tier(tier)
                .build();
            for &mode in modes {
                let (warmup, runs) = if mode == "full_debug_hook"
                    && matches!(workload, "arithmetic-loop" | "richards")
                {
                    (1, 3)
                } else {
                    (WARMUP, RUNS)
                };
                for _ in 0..warmup {
                    let _ = run_mode(&engine, &module, mode);
                }
                let mut times = Vec::with_capacity(runs);
                for _ in 0..runs {
                    times.push(run_mode(&engine, &module, mode));
                }
                let raw = format!("{times:?}");
                let s = summarize(&mut times);
                println!(
                    "{profile:<4} {workload:<16} {tier_name} {mode:<18} med={:8.3}ms p95={:8.3}ms min={:8.3}ms",
                    s.median_ms, s.p95_ms, s.min_ms
                );
                rows.push(format!(
                    "    {{\"profile\":\"{profile}\",\"workload\":\"{workload}\",\"tier\":\"{tier_name}\",\"mode\":\"{mode}\",\"warmup\":{warmup},\"runs\":{runs},\"raw_ms\":{raw},\"p99_ms\":{},\"median_ms\":{:.4},\"p95_ms\":{:.4},\"min_ms\":{:.4}}}",
                    times[runs-1],s.median_ms, s.p95_ms, s.min_ms
                ));
            }
        }
    }

    if let Some(out) = json_out {
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        let json = format!(
            "{{\n  \"profile\": \"{profile}\",\n  \"warmup\": {WARMUP},\n  \"runs\": {RUNS},\n  \"results\": [\n{}\n  ]\n}}\n",
            rows.join(",\n")
        );
        fs::write(&out, json).expect("write json");
    }
}
