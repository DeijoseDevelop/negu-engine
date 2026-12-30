use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::process::Command;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{env, fs, path::Path, path::PathBuf, process::ExitCode};

use negu_engine::{
    Engine, Error, ExecutionTier, GcCycleStats, HeapStats, NBC_MAGIC, Observer, Value, disassemble,
};

const DEFAULT_BUDGET: usize = 500_000_000;
const DEFAULT_CLI_MAX_JOBS: usize = 65_536;
const DEFAULT_BENCH_RUNS: usize = 15;
const DEFAULT_BENCH_WARMUP: usize = 3;

const USAGE: &str = "\
Uso:
  negu run <archivo.js|archivo.mjs|archivo.nbc> [--module] [--heap-limit <bytes|K|M>] [--stack-limit <frames>] [--budget <instrucciones>] [--max-jobs <N>] [--tier <t0|t1>] [--trace-gc] [--profile-json <salida.json>] [--source-map <ruta.map>]
  negu build <archivo.js|archivo.nbc> --target <bytecode|native> [-o <salida>] [--strip-debug] [--backend <cranelift|llvm>] [--opt <0|2|3|z>]
  negu inspect <archivo.nbc>
  negu benchmark <archivo.js|archivo.nbc> [--runs <N>] [--warmup <W>] [--mode <source|bytecode|both>] [--budget <instrucciones>] [--heap-limit <bytes|K|M>] [--max-jobs <N>] [--tier <t0|t1>] [--json <salida.json>]
  negu --help | --version | --profiles";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BenchMode {
    Source,
    Bytecode,
    Both,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CliCmd {
    Profiles,
    Help,
    Version,
    Run {
        path: PathBuf,
        heap_limit: Option<usize>,
        stack_limit: Option<usize>,
        budget: usize,
        max_jobs: usize,
        tier: ExecutionTier,
        is_module: bool,
        trace_gc: bool,
        profile_json: Option<PathBuf>,
        source_map: Option<PathBuf>,
    },
    Build {
        input: PathBuf,
        target: String,
        output: Option<PathBuf>,
        strip_debug: bool,
        backend: Option<String>,
        opt: Option<String>,
    },
    Inspect {
        path: PathBuf,
    },
    Benchmark {
        path: PathBuf,
        runs: usize,
        warmup: usize,
        mode: BenchMode,
        budget: usize,
        heap_limit: Option<usize>,
        max_jobs: usize,
        tier: ExecutionTier,
        json_out: Option<PathBuf>,
    },
}

#[derive(Clone, Debug)]
struct BenchStats {
    median_ms: f64,
    stdev_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    min_ms: f64,
    max_ms: f64,
    raw_ms: Vec<f64>,
    heap: HeapStats,
}

fn parse_size_bytes(raw: &str) -> Result<usize, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("tamaño vacío".into());
    }
    let (num_str, mult) = if let Some(s) = trimmed.strip_suffix(['k', 'K']) {
        (s, 1024usize)
    } else if let Some(s) = trimmed.strip_suffix(['m', 'M']) {
        (s, 1024usize * 1024usize)
    } else if let Some(s) = trimmed.strip_suffix(['g', 'G']) {
        (s, 1024usize * 1024usize * 1024usize)
    } else if let Some(s) = trimmed.strip_suffix(['b', 'B']) {
        (s, 1usize)
    } else {
        (trimmed, 1usize)
    };
    let value = num_str
        .trim()
        .parse::<usize>()
        .map_err(|_| format!("tamaño inválido: {raw}"))?;
    value
        .checked_mul(mult)
        .ok_or_else(|| format!("desbordamiento en tamaño: {raw}"))
}

fn parse_usize_flag(name: &str, raw: &str) -> Result<usize, String> {
    let val = raw
        .parse::<usize>()
        .map_err(|_| format!("valor inválido para {name}: {raw}"))?;
    if val == 0 && name != "--warmup" {
        return Err(format!("{name} debe ser mayor que 0"));
    }
    Ok(val)
}

fn parse_args(args: &[String]) -> Result<CliCmd, String> {
    if args.is_empty() {
        return Err(USAGE.into());
    }
    match args[0].as_str() {
        "--profiles" if args.len() == 1 => Ok(CliCmd::Profiles),
        "--help" | "-h" if args.len() == 1 => Ok(CliCmd::Help),
        "--version" | "-V" if args.len() == 1 => Ok(CliCmd::Version),
        "run" => {
            if args.len() < 2 {
                return Err(USAGE.into());
            }
            let path = PathBuf::from(&args[1]);
            let mut heap_limit = None;
            let mut stack_limit = None;
            let mut budget = DEFAULT_BUDGET;
            let mut max_jobs = DEFAULT_CLI_MAX_JOBS;
            let mut tier = ExecutionTier::T1;
            let mut is_module = false;
            let mut trace_gc = false;
            let mut profile_json = None;
            let mut source_map = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--module" => {
                        is_module = true;
                        i += 1;
                    }
                    "--trace-gc" => {
                        trace_gc = true;
                        i += 1;
                    }
                    "--profile-json" => {
                        let val = args.get(i + 1).ok_or("falta ruta para --profile-json")?;
                        profile_json = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--source-map" => {
                        let val = args.get(i + 1).ok_or("falta ruta para --source-map")?;
                        source_map = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--heap-limit" => {
                        let val = args.get(i + 1).ok_or("falta valor para --heap-limit")?;
                        heap_limit = Some(parse_size_bytes(val)?);
                        i += 2;
                    }
                    "--stack-limit" => {
                        let val = args.get(i + 1).ok_or("falta valor para --stack-limit")?;
                        stack_limit = Some(parse_usize_flag("--stack-limit", val)?);
                        i += 2;
                    }
                    "--budget" => {
                        let val = args.get(i + 1).ok_or("falta valor para --budget")?;
                        budget = parse_usize_flag("--budget", val)?;
                        i += 2;
                    }
                    "--max-jobs" => {
                        let val = args.get(i + 1).ok_or("falta valor para --max-jobs")?;
                        max_jobs = parse_usize_flag("--max-jobs", val)?;
                        i += 2;
                    }
                    "--tier" => {
                        let val = args.get(i + 1).ok_or("falta valor para --tier")?;
                        tier = parse_tier(val)?;
                        i += 2;
                    }
                    other => return Err(format!("opción desconocida en run: {other}\n{USAGE}")),
                }
            }
            Ok(CliCmd::Run {
                path,
                heap_limit,
                stack_limit,
                budget,
                max_jobs,
                tier,
                is_module,
                trace_gc,
                profile_json,
                source_map,
            })
        }
        "build" => {
            if args.len() < 2 {
                return Err(USAGE.into());
            }
            let input = PathBuf::from(&args[1]);
            let mut target = None;
            let mut output = None;
            let mut strip_debug = false;
            let mut backend = None;
            let mut opt = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--target" => {
                        let val = args.get(i + 1).ok_or("falta valor para --target")?;
                        target = Some(val.clone());
                        i += 2;
                    }
                    "-o" | "--output" => {
                        let val = args.get(i + 1).ok_or("falta ruta de salida para -o")?;
                        output = Some(PathBuf::from(val));
                        i += 2;
                    }
                    "--strip-debug" => {
                        strip_debug = true;
                        i += 1;
                    }
                    "--backend" => {
                        let val = args.get(i + 1).ok_or("falta valor para --backend")?;
                        backend = Some(val.clone());
                        i += 2;
                    }
                    "--opt" => {
                        let val = args.get(i + 1).ok_or("falta valor para --opt")?;
                        opt = Some(val.clone());
                        i += 2;
                    }
                    other => return Err(format!("opción desconocida en build: {other}\n{USAGE}")),
                }
            }
            let target = target.ok_or_else(|| format!("falta --target\n{USAGE}"))?;
            Ok(CliCmd::Build {
                input,
                target,
                output,
                strip_debug,
                backend,
                opt,
            })
        }
        "inspect" => {
            if args.len() != 2 {
                return Err(USAGE.into());
            }
            Ok(CliCmd::Inspect {
                path: PathBuf::from(&args[1]),
            })
        }
        "benchmark" => {
            if args.len() < 2 {
                return Err(USAGE.into());
            }
            let path = PathBuf::from(&args[1]);
            let mut runs = DEFAULT_BENCH_RUNS;
            let mut warmup = DEFAULT_BENCH_WARMUP;
            let mut mode = BenchMode::Both;
            let mut budget = DEFAULT_BUDGET;
            let mut max_jobs = DEFAULT_CLI_MAX_JOBS;
            let mut heap_limit = None;
            let mut tier = ExecutionTier::T1;
            let mut json_out = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--runs" => {
                        let val = args.get(i + 1).ok_or("falta valor para --runs")?;
                        runs = parse_usize_flag("--runs", val)?;
                        i += 2;
                    }
                    "--warmup" => {
                        let val = args.get(i + 1).ok_or("falta valor para --warmup")?;
                        warmup = parse_usize_flag("--warmup", val)?;
                        i += 2;
                    }
                    "--mode" => {
                        let val = args.get(i + 1).ok_or("falta valor para --mode")?;
                        mode = match val.as_str() {
                            "source" => BenchMode::Source,
                            "bytecode" => BenchMode::Bytecode,
                            "both" => BenchMode::Both,
                            _ => return Err(format!("modo inválido para --mode: {val}")),
                        };
                        i += 2;
                    }
                    "--budget" => {
                        let val = args.get(i + 1).ok_or("falta valor para --budget")?;
                        budget = parse_usize_flag("--budget", val)?;
                        i += 2;
                    }
                    "--max-jobs" => {
                        let val = args.get(i + 1).ok_or("falta valor para --max-jobs")?;
                        max_jobs = parse_usize_flag("--max-jobs", val)?;
                        i += 2;
                    }
                    "--heap-limit" => {
                        let val = args.get(i + 1).ok_or("falta valor para --heap-limit")?;
                        heap_limit = Some(parse_size_bytes(val)?);
                        i += 2;
                    }
                    "--tier" => {
                        let val = args.get(i + 1).ok_or("falta valor para --tier")?;
                        tier = parse_tier(val)?;
                        i += 2;
                    }
                    "--json" => {
                        let val = args.get(i + 1).ok_or("falta ruta para --json")?;
                        json_out = Some(PathBuf::from(val));
                        i += 2;
                    }
                    other => {
                        return Err(format!("opción desconocida en benchmark: {other}\n{USAGE}"));
                    }
                }
            }
            Ok(CliCmd::Benchmark {
                path,
                runs,
                warmup,
                mode,
                budget,
                heap_limit,
                max_jobs,
                tier,
                json_out,
            })
        }
        _ => Err(USAGE.into()),
    }
}

fn format_number(number: f64) -> String {
    if number.is_nan() {
        "NaN".to_string()
    } else if number.is_infinite() {
        if number.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        }
    } else if number == 0.0 {
        "0".to_string()
    } else {
        number.to_string()
    }
}

fn make_cli_rng() -> Rc<dyn Fn() -> f64> {
    let state = std::cell::Cell::new(0u64);
    Rc::new(move || {
        let mut s = state.get();
        if s == 0 {
            #[cfg(unix)]
            if let Ok(mut f) = fs::File::open("/dev/urandom") {
                use std::io::Read;
                let mut buf = [0u8; 8];
                if f.read_exact(&mut buf).is_ok() {
                    s = u64::from_le_bytes(buf);
                }
            }
            if s == 0 {
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0x9e37_79b9_7f4a_7c15);
                s = (nanos ^ (std::process::id() as u64).rotate_left(32)) | 1;
            }
        }
        let mut z = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        state.set(if z == 0 { 1 } else { z });
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        ((z >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    })
}

fn format_error(err: Error) -> String {
    match err {
        Error::SyntaxError(msg) => msg,
        Error::VerifyError(e) => format!("Bytecode .nbc inválido: {e:?}"),
        Error::BudgetExceeded => "Presupuesto de instrucciones agotado.".into(),
        Error::StackOverflow => "RangeError: desbordamiento de pila de llamadas.".into(),
        Error::Interrupted => "Ejecución interrumpida por el host.".into(),
        Error::NonResumable(reason) => format!("Contexto no reanudable: {reason}"),
        Error::JobQueueFull => "Cola de trabajos llena.".into(),
        Error::ModuleLimitExceeded => "Límite de módulos por contexto excedido.".into(),
        Error::TypeError => "TypeError: error de tipo en tiempo de ejecución.".into(),
        Error::InvalidBytecode => "Bytecode inválido.".into(),
        Error::InvalidProgram => {
            "Programa instalado inválido o perteneciente a otro contexto.".into()
        }
        Error::OutOfMemory => "Memoria del heap agotada.".into(),
        Error::UncaughtException {
            name,
            message,
            stack,
        } => {
            if stack.is_empty() {
                format!("{name}: {message}")
            } else {
                format!("{name}: {message}\n{stack}")
            }
        }
    }
}

fn parse_tier(raw: &str) -> Result<ExecutionTier, String> {
    match raw {
        "t0" | "T0" => Ok(ExecutionTier::T0),
        "t1" | "T1" => Ok(ExecutionTier::T1),
        _ => Err(format!(
            "tier inválido para --tier: {raw} (esperado: t0|t1)"
        )),
    }
}

fn build_engine(
    budget: usize,
    heap_limit: Option<usize>,
    stack_limit: Option<usize>,
    max_jobs: usize,
    tier: ExecutionTier,
) -> Engine {
    let mut b = Engine::builder()
        .instruction_budget(budget)
        .max_jobs(max_jobs)
        .execution_tier(tier);
    if let Some(h) = heap_limit {
        b = b.heap_limit(h);
    }
    if let Some(s) = stack_limit {
        b = b.stack_limit(s);
    }
    b.build()
}

fn is_nbc_input(path: &Path, bytes: &[u8]) -> bool {
    bytes.starts_with(&NBC_MAGIC)
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("nbc"))
}

fn json_opt_str(s: Option<&str>) -> String {
    match s {
        Some(v) => format!("\"{}\"", json_escape(v)),
        None => "null".into(),
    }
}

fn json_opt_u32(v: Option<u32>) -> String {
    match v {
        Some(n) => n.to_string(),
        None => "null".into(),
    }
}

struct CliObsData {
    gc_cycles: Vec<GcCycleStats>,
    samples: BTreeMap<(u32, u32), u64>,
    pc_samples: BTreeMap<(u32, u32, usize), u64>,
    total_samples: u64,
}

struct CliObserver {
    trace_gc: bool,
    data: Rc<RefCell<CliObsData>>,
}

impl Observer for CliObserver {
    fn on_gc_cycle(&mut self, stats: GcCycleStats) {
        if self.trace_gc {
            eprintln!(
                "[gc] cycle={} before={}B after={}B reclaimed={}B live_objs={} live_strs={} eph_passes={} pause_us={}",
                stats.cycle,
                stats.before_bytes,
                stats.after_bytes,
                stats.reclaimed_bytes,
                stats.live_objects,
                stats.live_strings,
                stats.ephemeron_passes,
                stats.pause_us
            );
        }
        self.data.borrow_mut().gc_cycles.push(stats);
    }

    fn on_sample(&mut self, mod_id: u32, fn_idx: u32, pc: usize) {
        let mut d = self.data.borrow_mut();
        *d.samples.entry((mod_id, fn_idx)).or_insert(0) += 1;
        *d.pc_samples.entry((mod_id, fn_idx, pc)).or_insert(0) += 1;
        d.total_samples = d.total_samples.saturating_add(1);
    }
}

#[allow(clippy::too_many_arguments)]
fn run_file(
    path: PathBuf,
    heap_limit: Option<usize>,
    stack_limit: Option<usize>,
    budget: usize,
    max_jobs: usize,
    tier: ExecutionTier,
    is_module: bool,
    trace_gc: bool,
    profile_json: Option<PathBuf>,
    source_map: Option<PathBuf>,
) -> Result<(), String> {
    let bytes = fs::read(&path).map_err(|e| format!("{path:?}: {e}"))?;
    #[cfg(not(feature = "full"))]
    if source_map.is_some() {
        return Err("--source-map requiere compilar negu-cli con --features full".into());
    }
    #[cfg(feature = "full")]
    let parsed_map = if let Some(map_path) = source_map.as_ref() {
        let raw = fs::read_to_string(map_path).map_err(|e| format!("{map_path:?}: {e}"))?;
        Some(negu_engine::SourceMap::parse(&raw).map_err(|e| format!("{map_path:?}: {e}"))?)
    } else {
        None
    };

    let engine = build_engine(budget, heap_limit, stack_limit, max_jobs, tier);
    let mut ctx = engine.create_context().map_err(format_error)?;
    ctx.set_clock(Rc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }));
    ctx.set_random(make_cli_rng());
    let sample_interval: u64 = if profile_json.is_some() { 256 } else { 0 };
    let obs_data = if trace_gc || profile_json.is_some() {
        let data = Rc::new(RefCell::new(CliObsData {
            gc_cycles: Vec::new(),
            samples: BTreeMap::new(),
            pc_samples: BTreeMap::new(),
            total_samples: 0,
        }));
        ctx.set_observer(
            Box::new(CliObserver {
                trace_gc,
                data: Rc::clone(&data),
            }),
            sample_interval,
        );
        if profile_json.is_some() {
            ctx.set_tier1_counters_enabled(true);
            ctx.set_alloc_profiling(true);
        }
        Some(data)
    } else {
        None
    };

    // Inyección explícita de la capacidad `print` desde el host CLI (§1, §20).
    let printed = Rc::new(Cell::new(false));
    let printed_flag = Rc::clone(&printed);
    Engine::register_native(
        &mut ctx,
        "print",
        1,
        Engine::make_host_callback(move |ctx, _this, args| {
            printed_flag.set(true);
            for (i, &arg) in args.iter().enumerate() {
                if i > 0 {
                    print!(" ");
                }
                print!("{}", ctx.format_value(arg));
            }
            println!();
            Ok(Value::UNDEFINED)
        }),
    )
    .map_err(format_error)?;

    let run_start = Instant::now();
    let value = if is_nbc_input(&path, &bytes) {
        let module = engine
            .load_nbc_arc(std::sync::Arc::from(bytes))
            .map_err(format_error)?;
        #[cfg(feature = "full")]
        if let Some(map) = parsed_map {
            let id = engine
                .load_module_with_debug(&mut ctx, module, Some(map), None)
                .map_err(format_error)?;
            match engine
                .debug_start_loaded(&mut ctx, id, &[], negu_engine::DebugStepMode::Continue)
                .map_err(format_error)?
            {
                negu_engine::RunOutcome::Completed(v) => v,
                negu_engine::RunOutcome::Paused(session) => {
                    session.abort();
                    return Err("sesión pausada inesperadamente en negu run".into());
                }
            }
        } else {
            engine.run_module(&mut ctx, module).map_err(format_error)?
        }
        #[cfg(not(feature = "full"))]
        {
            engine.run_module(&mut ctx, module).map_err(format_error)?
        }
    } else if is_module || path.extension().is_some_and(|e| e == "mjs") {
        struct FsModuleLoader;
        impl negu_engine::ModuleLoader for FsModuleLoader {
            fn resolve(
                &mut self,
                specifier: &str,
                referrer: Option<&str>,
            ) -> Result<String, Error> {
                let p = if let Some(r) = referrer {
                    Path::new(r)
                        .parent()
                        .unwrap_or_else(|| Path::new("."))
                        .join(specifier)
                } else {
                    PathBuf::from(specifier)
                };
                fs::canonicalize(&p)
                    .map(|c| c.to_string_lossy().into_owned())
                    .map_err(|e| Error::SyntaxError(format!("{specifier}: {e}")))
            }

            fn load(&mut self, resolved_id: &str) -> Result<String, Error> {
                fs::read_to_string(resolved_id)
                    .map_err(|e| Error::SyntaxError(format!("{resolved_id}: {e}")))
            }
        }
        let canon = fs::canonicalize(&path)
            .map(|c| c.to_string_lossy().into_owned())
            .map_err(|e| format!("{path:?}: {e}"))?;
        let mut loader = FsModuleLoader;
        engine
            .eval_module(&mut ctx, &canon, &mut loader)
            .map_err(format_error)?
    } else {
        let source =
            String::from_utf8(bytes).map_err(|e| format!("{path:?}: UTF-8 inválido: {e}"))?;
        #[cfg(feature = "full")]
        if let Some(map) = parsed_map {
            engine
                .eval_in_with_debug(&mut ctx, &source, Some(map))
                .map_err(format_error)?
        } else {
            engine.eval_in(&mut ctx, &source).map_err(format_error)?
        }
        #[cfg(not(feature = "full"))]
        {
            engine.eval_in(&mut ctx, &source).map_err(format_error)?
        }
    };

    while engine
        .poll_jobs(&mut ctx, usize::MAX)
        .map_err(format_error)?
        > 0
    {}
    let elapsed_ms = run_start.elapsed().as_secs_f64() * 1000.0;
    let instructions_executed = budget.saturating_sub(ctx.last_budget_left);

    if !printed.get() && !value.is_undefined() {
        if let Some(n) = value.as_number() {
            println!("{}", format_number(n));
        } else {
            println!("{}", ctx.format_value(value));
        }
    }
    if let (Some(out_path), Some(data)) = (profile_json, obs_data) {
        let mem = ctx.memory_profile();
        let diag = mem.heap;
        let t1 = mem.tier1_stats;
        let d = data.borrow();
        let mut json = String::from("{\n  \"schema_version\": 2,\n");
        json.push_str(&format!(
            "  \"sampling\": {{\"sample_kind\":\"instruction_counter\",\"timing_kind\":\"monotonic_wall_ms\",\"sample_interval_instructions\":{sample_interval},\"instructions_executed\":{instructions_executed},\"total_samples\":{},\"elapsed_ms\":{elapsed_ms:.4}}},\n",
            d.total_samples
        ));
        json.push_str("  \"heap\": {\n");
        json.push_str(&format!(
            "    \"allocated_bytes\": {}, \"peak_bytes\": {}, \"live_objects\": {}, \"live_strings\": {}, \"shapes_count\": {}, \"total_collections\": {}, \"total_reclaimed_bytes\": {}\n  }},\n",
            diag.allocated_bytes,
            diag.peak_bytes,
            diag.live_objects,
            diag.live_strings,
            diag.shapes_count,
            diag.total_collections,
            diag.total_reclaimed_bytes
        ));
        json.push_str("  \"gc_cycles\": [");
        for (i, c) in d.gc_cycles.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"cycle\":{},\"before_bytes\":{},\"after_bytes\":{},\"reclaimed_bytes\":{},\"ephemeron_passes\":{},\"pause_us\":{}}}",
                c.cycle,
                c.before_bytes,
                c.after_bytes,
                c.reclaimed_bytes,
                c.ephemeron_passes,
                c.pause_us
            ));
        }
        json.push_str("],\n  \"samples\": [");
        for (i, (&(m, f), &cnt)) in d.samples.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"module_id\":{m},\"fn_idx\":{f},\"count\":{cnt}}}"
            ));
        }
        json.push_str("],\n  \"pc_samples\": [");
        for (i, (&(m, f, pc), &cnt)) in d.pc_samples.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            let loc = ctx.resolve_location(m, f, pc);
            let fn_name = loc.as_ref().and_then(|l| l.function_name.as_deref());
            let gen_line = loc.as_ref().and_then(|l| l.gen_line);
            let gen_col = loc.as_ref().and_then(|l| l.gen_column);
            let orig_src = loc.as_ref().and_then(|l| l.orig_source.as_deref());
            let orig_line = loc.as_ref().and_then(|l| l.orig_line);
            let orig_col = loc.as_ref().and_then(|l| l.orig_column);
            let orig_name = loc.as_ref().and_then(|l| l.orig_name.as_deref());
            let complete = loc
                .as_ref()
                .is_some_and(|l| l.has_debug_info && l.has_source_map);
            json.push_str(&format!(
                "{{\"module_id\":{m},\"fn_idx\":{f},\"pc\":{pc},\"count\":{cnt},\"function\":{},\"gen_line\":{},\"gen_column\":{},\"orig_source\":{},\"orig_line\":{},\"orig_column\":{},\"orig_name\":{},\"maps_complete\":{complete}}}",
                json_opt_str(fn_name),
                json_opt_u32(gen_line),
                json_opt_u32(gen_col),
                json_opt_str(orig_src),
                json_opt_u32(orig_line),
                json_opt_u32(orig_col),
                json_opt_str(orig_name),
            ));
        }
        json.push_str("],\n  \"memory_profile\": {\n");
        json.push_str(&format!(
            "    \"maps_complete\": {}, \"pressure_ratio_pct\": {}, \"total_gc_pause_us\": {}, \"total_allocs\": {}, \"total_bytes\": {},\n    \"categories\": {{",
            mem.maps_complete,
            mem.pressure_ratio_pct,
            mem.total_gc_pause_us,
            mem.allocations.total_allocs,
            mem.allocations.total_bytes,
        ));
        for idx in 0..negu_engine::AllocCategory::COUNT {
            if idx > 0 {
                json.push(',');
            }
            let cat = match idx {
                0 => negu_engine::AllocCategory::Ordinary,
                1 => negu_engine::AllocCategory::Array,
                2 => negu_engine::AllocCategory::String,
                3 => negu_engine::AllocCategory::Rope,
                4 => negu_engine::AllocCategory::Function,
                5 => negu_engine::AllocCategory::ClosureUpvalue,
                6 => negu_engine::AllocCategory::BigInt,
                7 => negu_engine::AllocCategory::Buffer,
                8 => negu_engine::AllocCategory::Collection,
                9 => negu_engine::AllocCategory::RegExp,
                10 => negu_engine::AllocCategory::PromiseOrGenerator,
                11 => negu_engine::AllocCategory::Shape,
                12 => negu_engine::AllocCategory::Overflow,
                _ => negu_engine::AllocCategory::Other,
            };
            let st = mem.allocations.get(cat);
            json.push_str(&format!(
                "\"{}\":{{\"count\":{},\"bytes\":{}}}",
                cat.name(),
                st.count,
                st.bytes
            ));
        }
        json.push_str("},\n    \"site_allocations\": [");
        for (i, site) in mem.site_allocations.iter().take(128).enumerate() {
            if i > 0 {
                json.push(',');
            }
            let gen_line = site.location.as_ref().and_then(|l| l.gen_line);
            let orig_src = site
                .location
                .as_ref()
                .and_then(|l| l.orig_source.as_deref());
            let orig_line = site.location.as_ref().and_then(|l| l.orig_line);
            json.push_str(&format!(
                "{{\"module_id\":{},\"fn_idx\":{},\"pc\":{},\"category\":\"{}\",\"count\":{},\"bytes\":{},\"gen_line\":{},\"orig_source\":{},\"orig_line\":{}}}",
                site.module_id,
                site.fn_idx,
                site.pc,
                site.category.name(),
                site.count,
                site.bytes,
                json_opt_u32(gen_line),
                json_opt_str(orig_src),
                json_opt_u32(orig_line),
            ));
        }
        json.push_str("]\n  },\n  \"tier1\": {");
        json.push_str(&format!(
            "\"hits\":{},\"misses\":{},\"megamorphic_sites\":{},\"ic_bytes\":{},\"peak_ic_bytes\":{}",
            t1.get_hits.saturating_add(t1.set_hits),
            t1.get_misses.saturating_add(t1.set_misses),
            t1.megamorphic_sites,
            t1.ic_table_bytes,
            t1.peak_ic_table_bytes
        ));
        json.push_str("}\n}\n");
        fs::write(&out_path, json).map_err(|e| format!("{out_path:?}: {e}"))?;
    }
    Ok(())
}

fn find_negu_aot_bin() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "negu-aot.exe"
    } else {
        "negu-aot"
    };
    if let Some(raw) = env::var_os("NEGU_AOT_BIN") {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(cur) = env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
        for anc in cur.ancestors().skip(1) {
            for prof in ["release", "debug"] {
                let cand = anc
                    .join("backends/negu-aot/target")
                    .join(prof)
                    .join(exe_name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    for prof in ["release", "debug"] {
        let cand = PathBuf::from("backends/negu-aot/target")
            .join(prof)
            .join(exe_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join(exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn build_target(
    input: PathBuf,
    target: String,
    output: Option<PathBuf>,
    strip_debug: bool,
    backend: Option<String>,
    opt: Option<String>,
) -> Result<(), String> {
    match target.as_str() {
        "bytecode" => {
            if backend.is_some() || opt.is_some() {
                return Err(
                    "las opciones --backend y --opt solo aplican con --target native".into(),
                );
            }
            let source = fs::read_to_string(&input).map_err(|e| format!("{input:?}: {e}"))?;
            let engine = Engine::builder().build();
            let nbc = if strip_debug {
                engine.compile_to_nbc_compact(&source)
            } else {
                engine.compile_to_nbc(&source)
            }
            .map_err(format_error)?;
            // Garantía de que solo emitimos `.nbc` verificado.
            let _ = engine.load_nbc(&nbc).map_err(format_error)?;
            let out_path = output.unwrap_or_else(|| input.with_extension("nbc"));
            fs::write(&out_path, &nbc).map_err(|e| format!("{out_path:?}: {e}"))?;
            Ok(())
        }
        "native" => {
            if let Some(b) = backend.as_deref()
                && !matches!(b, "cranelift" | "llvm")
            {
                return Err(format!(
                    "backend inválido para --backend: {b} (esperado: cranelift|llvm)"
                ));
            }
            if let Some(o) = opt.as_deref()
                && !matches!(o, "0" | "O0" | "2" | "O2" | "3" | "O3" | "z" | "s" | "Oz")
            {
                return Err(format!(
                    "nivel inválido para --opt: {o} (esperado: 0|2|3|z)"
                ));
            }
            let aot_bin = find_negu_aot_bin().ok_or_else(|| {
                "no se encontró el compilador opcional `negu-aot`. Compílalo con:\n  cargo build --release --manifest-path backends/negu-aot/Cargo.toml\no especifica su ruta en la variable de entorno NEGU_AOT_BIN.".to_string()
            })?;
            let raw = fs::read(&input).map_err(|e| format!("{input:?}: {e}"))?;
            let engine = Engine::builder().build();
            let mut temp_nbc: Option<PathBuf> = None;
            let nbc_input = if raw.starts_with(&NBC_MAGIC) {
                let _ = engine.load_nbc(&raw).map_err(format_error)?;
                input.clone()
            } else {
                let source = String::from_utf8(raw)
                    .map_err(|e| format!("{input:?}: UTF-8 inválido: {e}"))?;
                let nbc = if strip_debug {
                    engine.compile_to_nbc_compact(&source)
                } else {
                    engine.compile_to_nbc(&source)
                }
                .map_err(format_error)?;
                let _ = engine.load_nbc(&nbc).map_err(format_error)?;
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let tmp =
                    env::temp_dir().join(format!("negu_build_{}_{nanos}.nbc", std::process::id()));
                fs::write(&tmp, &nbc).map_err(|e| format!("{tmp:?}: {e}"))?;
                temp_nbc = Some(tmp.clone());
                tmp
            };
            let out_path = output
                .unwrap_or_else(|| input.with_extension(if cfg!(windows) { "exe" } else { "" }));
            let mut cmd = Command::new(&aot_bin);
            cmd.arg("build").arg(&nbc_input).arg("-o").arg(&out_path);
            if let Some(b) = backend.as_deref() {
                cmd.arg("--backend").arg(b);
            }
            if let Some(o) = opt.as_deref() {
                cmd.arg("--opt").arg(o);
            }
            let status_res = cmd.status();
            if let Some(tmp) = temp_nbc {
                let _ = fs::remove_file(tmp);
            }
            let status = status_res
                .map_err(|e| format!("no se pudo ejecutar {}: {e}", aot_bin.display()))?;
            if !status.success() {
                return Err(format!("negu-aot falló ({status})"));
            }
            Ok(())
        }
        other => Err(format!(
            "target desconocido: {other} (esperado: bytecode|native)"
        )),
    }
}

fn inspect_nbc(path: PathBuf) -> Result<(), String> {
    let bytes = fs::read(&path).map_err(|e| format!("{path:?}: {e}"))?;
    let len = bytes.len();
    let engine = Engine::builder().build();
    let module = engine
        .load_nbc_arc(std::sync::Arc::from(bytes))
        .map_err(format_error)?;
    let header = module.header();
    println!("Archivo: {} ({} bytes)", path.display(), len);
    println!(
        "Cabecera: .nbc v{}.{}, features=0x{:x}, entry_fn={}, funciones={}, átomos={}, constantes={}, código={} B, excepciones={}, debug={} B",
        header.major,
        header.minor,
        header.features,
        module.entry_fn(),
        module.functions().len(),
        module.atoms().len(),
        module.constants().len(),
        module.code().len(),
        module.exceptions().len(),
        module.debug().len(),
    );
    print!("{}", disassemble(&module));
    Ok(())
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn summarize_samples(raw_ms: Vec<f64>, heap: HeapStats) -> BenchStats {
    let mut sorted = raw_ms.clone();
    sorted.sort_by(f64::total_cmp);
    let n = raw_ms.len() as f64;
    let mean = raw_ms.iter().sum::<f64>() / n;
    let var = if raw_ms.len() > 1 {
        raw_ms.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1.0)
    } else {
        0.0
    };
    let median_ms = if sorted.len() % 2 == 1 {
        sorted[sorted.len() / 2]
    } else {
        let mid = sorted.len() / 2;
        (sorted[mid - 1] + sorted[mid]) * 0.5
    };
    BenchStats {
        median_ms,
        stdev_ms: var.sqrt(),
        p95_ms: percentile_sorted(&sorted, 0.95),
        p99_ms: percentile_sorted(&sorted, 0.99),
        min_ms: sorted.first().copied().unwrap_or(0.0),
        max_ms: sorted.last().copied().unwrap_or(0.0),
        raw_ms,
        heap,
    }
}

fn run_single_sample(
    engine: &Engine,
    source: Option<&str>,
    nbc_bytes: Option<&[u8]>,
) -> Result<(f64, HeapStats), String> {
    let mut ctx = engine.create_context().map_err(format_error)?;
    ctx.set_clock(Rc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }));
    ctx.set_random(make_cli_rng());
    Engine::register_native(
        &mut ctx,
        "print",
        1,
        Engine::make_host_callback(|_ctx, _this, _args| Ok(Value::UNDEFINED)),
    )
    .map_err(format_error)?;

    let start = Instant::now();
    if let Some(src) = source {
        let _ = engine.eval_in(&mut ctx, src).map_err(format_error)?;
    } else if let Some(bytes) = nbc_bytes {
        let module = engine.load_nbc(bytes).map_err(format_error)?;
        let _ = engine.run_module(&mut ctx, module).map_err(format_error)?;
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok((elapsed_ms, ctx.heap_stats()))
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn format_bench_json(
    path: &Path,
    runs: usize,
    warmup: usize,
    nbc_debug_bytes: Option<usize>,
    nbc_compact_bytes: Option<usize>,
    source_stats: Option<&BenchStats>,
    bytecode_stats: Option<&BenchStats>,
) -> String {
    let format_mode = |name: &str, st: &BenchStats| -> String {
        let samples = st
            .raw_ms
            .iter()
            .map(|v| format!("{v:.4}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            concat!(
                "    \"{name}\": {{\n",
                "      \"median_ms\": {median:.4},\n",
                "      \"stdev_ms\": {stdev:.4},\n",
                "      \"p95_ms\": {p95:.4},\n",
                "      \"p99_ms\": {p99:.4},\n",
                "      \"min_ms\": {min:.4},\n",
                "      \"max_ms\": {max:.4},\n",
                "      \"samples_ms\": [{samples}],\n",
                "      \"heap\": {{\n",
                "        \"allocated_bytes\": {alloc},\n",
                "        \"peak_bytes\": {peak},\n",
                "        \"live_objects\": {objs},\n",
                "        \"live_strings\": {strs},\n",
                "        \"collections\": {cols},\n",
                "        \"bytes_reclaimed\": {recl}\n",
                "      }}\n",
                "    }}"
            ),
            name = name,
            median = st.median_ms,
            stdev = st.stdev_ms,
            p95 = st.p95_ms,
            p99 = st.p99_ms,
            min = st.min_ms,
            max = st.max_ms,
            samples = samples,
            alloc = st.heap.allocated_bytes,
            peak = st.heap.peak_bytes,
            objs = st.heap.live_objects,
            strs = st.heap.live_strings,
            cols = st.heap.collections,
            recl = st.heap.bytes_reclaimed,
        )
    };
    let mut modes = Vec::new();
    if let Some(st) = source_stats {
        modes.push(format_mode("source", st));
    }
    if let Some(st) = bytecode_stats {
        modes.push(format_mode("bytecode", st));
    }
    let dbg_json = nbc_debug_bytes
        .map(|n| n.to_string())
        .unwrap_or_else(|| "null".into());
    let cmp_json = nbc_compact_bytes
        .map(|n| n.to_string())
        .unwrap_or_else(|| "null".into());
    format!(
        concat!(
            "{{\n",
            "  \"version\": \"{ver}\",\n",
            "  \"file\": \"{file}\",\n",
            "  \"runs\": {runs},\n",
            "  \"warmup\": {warmup},\n",
            "  \"nbc_bytes_with_debug\": {dbg},\n",
            "  \"nbc_bytes_stripped\": {cmp},\n",
            "  \"modes\": {{\n{modes}\n  }}\n",
            "}}\n"
        ),
        ver = env!("CARGO_PKG_VERSION"),
        file = json_escape(&path.to_string_lossy()),
        runs = runs,
        warmup = warmup,
        dbg = dbg_json,
        cmp = cmp_json,
        modes = modes.join(",\n"),
    )
}

#[allow(clippy::too_many_arguments)]
fn benchmark_file(
    path: PathBuf,
    runs: usize,
    warmup: usize,
    requested_mode: BenchMode,
    budget: usize,
    heap_limit: Option<usize>,
    max_jobs: usize,
    tier: ExecutionTier,
    json_out: Option<PathBuf>,
) -> Result<(), String> {
    let bytes = fs::read(&path).map_err(|e| format!("{path:?}: {e}"))?;
    let engine = build_engine(budget, heap_limit, None, max_jobs, tier);
    let input_is_nbc = is_nbc_input(&path, &bytes);
    let mode = if input_is_nbc {
        BenchMode::Bytecode
    } else {
        requested_mode
    };

    let (source_opt, nbc_with_debug, nbc_compact) = if input_is_nbc {
        (None, Some(bytes.clone()), None)
    } else {
        let src = String::from_utf8(bytes).map_err(|e| format!("{path:?}: UTF-8 inválido: {e}"))?;
        let dbg = engine.compile_to_nbc(&src).map_err(format_error)?;
        let cmp = engine.compile_to_nbc_compact(&src).map_err(format_error)?;
        (Some(src), Some(dbg), Some(cmp))
    };

    let mut source_stats = None;
    let mut bytecode_stats = None;

    if matches!(mode, BenchMode::Source | BenchMode::Both)
        && let Some(src) = source_opt.as_deref()
    {
        for _ in 0..warmup {
            let _ = run_single_sample(&engine, Some(src), None)?;
        }
        let mut samples = Vec::with_capacity(runs);
        let mut last_heap = HeapStats::default();
        for _ in 0..runs {
            let (ms, heap) = run_single_sample(&engine, Some(src), None)?;
            samples.push(ms);
            last_heap = heap;
        }
        let stats = summarize_samples(samples, last_heap);
        println!(
            "source   | mediana={:.3} ms  stdev={:.3} ms  p95={:.3} ms  p99={:.3} ms  min={:.3} ms  max={:.3} ms  peak_heap={} B  gc={}",
            stats.median_ms,
            stats.stdev_ms,
            stats.p95_ms,
            stats.p99_ms,
            stats.min_ms,
            stats.max_ms,
            stats.heap.peak_bytes,
            stats.heap.collections,
        );
        source_stats = Some(stats);
    }

    if matches!(mode, BenchMode::Bytecode | BenchMode::Both)
        && let Some(nbc) = nbc_with_debug.as_deref()
    {
        for _ in 0..warmup {
            let _ = run_single_sample(&engine, None, Some(nbc))?;
        }
        let mut samples = Vec::with_capacity(runs);
        let mut last_heap = HeapStats::default();
        for _ in 0..runs {
            let (ms, heap) = run_single_sample(&engine, None, Some(nbc))?;
            samples.push(ms);
            last_heap = heap;
        }
        let stats = summarize_samples(samples, last_heap);
        println!(
            "bytecode | mediana={:.3} ms  stdev={:.3} ms  p95={:.3} ms  p99={:.3} ms  min={:.3} ms  max={:.3} ms  peak_heap={} B  gc={}",
            stats.median_ms,
            stats.stdev_ms,
            stats.p95_ms,
            stats.p99_ms,
            stats.min_ms,
            stats.max_ms,
            stats.heap.peak_bytes,
            stats.heap.collections,
        );
        bytecode_stats = Some(stats);
    }

    if let (Some(dbg), Some(cmp)) = (nbc_with_debug.as_ref(), nbc_compact.as_ref()) {
        println!(
            "nbc      | con_debug={} B  sin_debug={} B",
            dbg.len(),
            cmp.len()
        );
    } else if let Some(nbc) = nbc_with_debug.as_ref() {
        println!("nbc      | tamaño={} B", nbc.len());
    }

    if let Some(out_path) = json_out {
        let json = format_bench_json(
            &path,
            runs,
            warmup,
            nbc_with_debug.as_ref().map(Vec::len),
            nbc_compact.as_ref().map(Vec::len),
            source_stats.as_ref(),
            bytecode_stats.as_ref(),
        );
        fs::write(&out_path, json).map_err(|e| format!("{out_path:?}: {e}"))?;
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    match parse_args(&args)? {
        CliCmd::Profiles => {
            let active = Engine::new(0).profile();
            let caps = negu_engine::compiled_capabilities();
            println!("Contratos de producto:");
            for profile in negu_engine::Profile::all() {
                let spec = profile.spec();
                println!(
                    "{} {} ({}) — {} [jit={}]",
                    if profile == active {
                        "* activo"
                    } else {
                        "        "
                    },
                    spec.name,
                    spec.status,
                    spec.ecmascript_scope,
                    if spec.supports_jit {
                        "disponible"
                    } else {
                        "no"
                    }
                );
            }
            println!(
                "Capacidades compiladas: default={:?} compiler={} nano={} full={} debug={} intl={} fixed_handles={} aot_hooks={} t1={} jit={} fixed_heap={:?}",
                caps.default_profile,
                caps.has_compiler,
                caps.has_nano,
                caps.has_full,
                caps.has_debug,
                caps.has_intl,
                caps.has_fixed_handles,
                caps.has_aot_hooks,
                caps.has_t1,
                caps.has_jit,
                caps.fixed_heap_status,
            );
        }
        CliCmd::Help => println!("{USAGE}"),
        CliCmd::Version => println!("negu {}", env!("CARGO_PKG_VERSION")),
        CliCmd::Run {
            path,
            heap_limit,
            stack_limit,
            budget,
            max_jobs,
            tier,
            is_module,
            trace_gc,
            profile_json,
            source_map,
        } => run_file(
            path,
            heap_limit,
            stack_limit,
            budget,
            max_jobs,
            tier,
            is_module,
            trace_gc,
            profile_json,
            source_map,
        )?,
        CliCmd::Build {
            input,
            target,
            output,
            strip_debug,
            backend,
            opt,
        } => build_target(input, target, output, strip_debug, backend, opt)?,
        CliCmd::Inspect { path } => inspect_nbc(path)?,
        CliCmd::Benchmark {
            path,
            runs,
            warmup,
            mode,
            budget,
            heap_limit,
            max_jobs,
            tier,
            json_out,
        } => benchmark_file(
            path, runs, warmup, mode, budget, heap_limit, max_jobs, tier, json_out,
        )?,
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("negu: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_special_ieee754_values_like_ecmascript() {
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(f64::INFINITY), "Infinity");
        assert_eq!(format_number(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(format_number(f64::NAN), "NaN");
    }

    #[test]
    fn parses_byte_sizes_and_cli_flags() {
        assert_eq!(parse_args(&["--profiles".into()]), Ok(CliCmd::Profiles));
        assert_eq!(parse_size_bytes("512").unwrap(), 512);
        assert_eq!(parse_size_bytes("64K").unwrap(), 64 * 1024);
        assert_eq!(parse_size_bytes("16m").unwrap(), 16 * 1024 * 1024);
        assert!(parse_size_bytes("0x10").is_err());

        let cmd = parse_args(&[
            "run".into(),
            "a.js".into(),
            "--heap-limit".into(),
            "32M".into(),
            "--stack-limit".into(),
            "256".into(),
            "--budget".into(),
            "1000".into(),
        ])
        .unwrap();
        assert_eq!(
            cmd,
            CliCmd::Run {
                path: PathBuf::from("a.js"),
                heap_limit: Some(32 * 1024 * 1024),
                stack_limit: Some(256),
                budget: 1000,
                max_jobs: DEFAULT_CLI_MAX_JOBS,
                tier: ExecutionTier::T1,
                is_module: false,
                trace_gc: false,
                profile_json: None,
                source_map: None,
            }
        );

        let build = parse_args(&[
            "build".into(),
            "a.js".into(),
            "--target".into(),
            "bytecode".into(),
            "--strip-debug".into(),
            "-o".into(),
            "a.nbc".into(),
        ])
        .unwrap();
        assert_eq!(
            build,
            CliCmd::Build {
                input: PathBuf::from("a.js"),
                target: "bytecode".into(),
                output: Some(PathBuf::from("a.nbc")),
                strip_debug: true,
                backend: None,
                opt: None,
            }
        );

        let build_native = parse_args(&[
            "build".into(),
            "a.js".into(),
            "--target".into(),
            "native".into(),
            "--backend".into(),
            "cranelift".into(),
            "--opt".into(),
            "3".into(),
            "-o".into(),
            "a_bin".into(),
        ])
        .unwrap();
        assert_eq!(
            build_native,
            CliCmd::Build {
                input: PathBuf::from("a.js"),
                target: "native".into(),
                output: Some(PathBuf::from("a_bin")),
                strip_debug: false,
                backend: Some("cranelift".into()),
                opt: Some("3".into()),
            }
        );
        assert!(
            build_target(
                PathBuf::from("a.js"),
                "bytecode".into(),
                None,
                false,
                Some("llvm".into()),
                None,
            )
            .is_err()
        );

        let bench = parse_args(&[
            "benchmark".into(),
            "a.js".into(),
            "--runs".into(),
            "7".into(),
            "--warmup".into(),
            "0".into(),
            "--mode".into(),
            "bytecode".into(),
            "--json".into(),
            "out.json".into(),
        ])
        .unwrap();
        assert_eq!(
            bench,
            CliCmd::Benchmark {
                path: PathBuf::from("a.js"),
                runs: 7,
                warmup: 0,
                mode: BenchMode::Bytecode,
                budget: DEFAULT_BUDGET,
                heap_limit: None,
                max_jobs: DEFAULT_CLI_MAX_JOBS,
                tier: ExecutionTier::T1,
                json_out: Some(PathBuf::from("out.json")),
            }
        );
    }

    #[test]
    fn computes_benchmark_stats_and_valid_json() {
        let stats = summarize_samples(vec![10.0, 20.0, 30.0, 40.0, 50.0], HeapStats::default());
        assert_eq!(stats.median_ms, 30.0);
        assert_eq!(stats.min_ms, 10.0);
        assert_eq!(stats.max_ms, 50.0);
        assert!((stats.stdev_ms - 15.8113).abs() < 0.01);
        assert_eq!(stats.p95_ms, 50.0);
        assert_eq!(stats.p99_ms, 50.0);

        let json = format_bench_json(
            &PathBuf::from("dir/\"test\".js"),
            5,
            1,
            Some(120),
            Some(80),
            Some(&stats),
            None,
        );
        assert!(json.contains("\"file\": \"dir/\\\"test\\\".js\""));
        assert!(json.contains("\"nbc_bytes_with_debug\": 120"));
        assert!(json.contains("\"nbc_bytes_stripped\": 80"));
        assert!(json.contains("\"median_ms\": 30.0000"));
    }
}
