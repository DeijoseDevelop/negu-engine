//! Conteo de trabajo de la VM para R4: instrucciones dinámicas, frecuencias de
//! opcodes y pares calientes por muestreo (`Observer`), estadísticas de T1,
//! asignaciones por las 14 categorías (`AllocCategory`) y ciclos/pausas de GC.
//! Permite `--no-counters` para comprobar sobrecarga con contadores apagados.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use negu_bytecode::opcodes::{self, op};
use negu_engine::{
    AllocCategory, Engine, ExecutionTier, GcCycleStats, HeapConfig, Nano, Observer, Value,
};

const ALL_CATEGORIES: [AllocCategory; AllocCategory::COUNT] = [
    AllocCategory::Ordinary,
    AllocCategory::Array,
    AllocCategory::String,
    AllocCategory::Rope,
    AllocCategory::Function,
    AllocCategory::ClosureUpvalue,
    AllocCategory::BigInt,
    AllocCategory::Buffer,
    AllocCategory::Collection,
    AllocCategory::RegExp,
    AllocCategory::PromiseOrGenerator,
    AllocCategory::Shape,
    AllocCategory::Overflow,
    AllocCategory::Other,
];

const BASE_WORKLOADS: [&str; 10] = [
    "startup",
    "fibonacci",
    "arithmetic-loop",
    "string-build",
    "array-ops",
    "object-shapes",
    "closures",
    "app-bundle",
    "richards",
    "deltablue",
];

struct SamplingObserver {
    samples: Rc<RefCell<Vec<(u32, u32, usize)>>>,
}

impl Observer for SamplingObserver {
    fn on_sample(&mut self, mod_id: u32, fn_idx: u32, pc: usize) {
        self.samples.borrow_mut().push((mod_id, fn_idx, pc));
    }
}

fn read_cpu_ns() -> Option<u64> {
    if let Ok(text) = fs::read_to_string("/proc/self/schedstat")
        && let Some(first) = text.split_whitespace().next()
        && let Ok(ns) = first.parse::<u64>()
    {
        return Some(ns);
    }
    None
}

fn decode_op_and_next(
    module: &negu_engine::VerifiedModule,
    fn_idx: u32,
    pc: usize,
) -> Option<(&'static str, &'static str)> {
    let fd = module.functions().get(fn_idx as usize)?;
    let start = fd.code_offset as usize;
    let end = start.checked_add(fd.code_len as usize)?;
    let code = module.code().get(start..end)?;
    if pc >= code.len() {
        return None;
    }
    let (opcode, wide, hdr_len) = if code[pc] == op::WIDE {
        if pc + 1 >= code.len() {
            return None;
        }
        (code[pc + 1], true, 2usize)
    } else {
        (code[pc], false, 1usize)
    };
    let spec = opcodes::spec(opcode)?;
    let next_pc = pc + hdr_len + opcodes::operands_len(spec, wide);
    let next_name = if next_pc < code.len() {
        let next_op = if code[next_pc] == op::WIDE && next_pc + 1 < code.len() {
            code[next_pc + 1]
        } else {
            code[next_pc]
        };
        opcodes::spec(next_op).map(|s| s.name).unwrap_or("UNKNOWN")
    } else {
        "END"
    };
    Some((spec.name, next_name))
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out
}

fn median_u128(mut vals: Vec<u128>) -> u128 {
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

fn run_workload(
    workload: &str,
    profile: &str,
    tier_str: &str,
    no_counters: bool,
    runs: usize,
    sample_interval: u64,
) -> Result<String, String> {
    let path = PathBuf::from(format!("benchmarks/workloads/{workload}.js"));
    let src = fs::read_to_string(&path).map_err(|e| format!("{path:?}: {e}"))?;
    let budget: usize = 500_000_000;
    let tier = match tier_str {
        "t0" => ExecutionTier::T0,
        "t1" => ExecutionTier::T1,
        other => return Err(format!("tier inválido: {other}")),
    };
    let compiler = Engine::builder()
        .instruction_budget(budget)
        .execution_tier(tier)
        .build();
    let nbc = compiler
        .compile_to_nbc_compact(&src)
        .map_err(|e| format!("{workload}: {e:?}"))?;
    let module = compiler
        .load_nbc(&nbc)
        .map_err(|e| format!("{workload}: {e:?}"))?;

    if profile == "nano" {
        let mut wall_samples = Vec::with_capacity(runs);
        let mut last_alloc = 0usize;
        let mut last_peak = 0usize;
        let mut last_collections = 0u64;
        let mut last_reclaimed = 0u64;
        for _ in 0..runs {
            let mut nano =
                Nano::new(budget, HeapConfig::default()).map_err(|e| format!("{e:?}"))?;
            nano.register_native(
                "print",
                1,
                Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
            )
            .map_err(|e| format!("{e:?}"))?;
            let t0 = Instant::now();
            let _ = nano
                .run_module(Arc::clone(&module))
                .map_err(|e| format!("{workload}: {e:?}"))?;
            wall_samples.push(t0.elapsed().as_nanos());
            let d = nano.heap_diagnostics();
            last_alloc = d.allocated_bytes;
            last_peak = d.peak_bytes;
            last_collections = d.total_collections;
            last_reclaimed = d.total_reclaimed_bytes;
        }
        return Ok(format!(
            "{{\"workload\":\"{workload}\",\"profile\":\"nano\",\"tier\":\"t0\",\"counters_enabled\":false,\
             \"runs\":{runs},\"wall_ns_median\":{},\"instructions_executed\":null,\
             \"heap_allocated_bytes\":{last_alloc},\"heap_peak_bytes\":{last_peak},\
             \"gc_collections\":{last_collections},\"gc_reclaimed_bytes\":{last_reclaimed}}}",
            median_u128(wall_samples),
        ));
    }

    let mut wall_samples = Vec::with_capacity(runs);
    let mut cpu_samples = Vec::with_capacity(runs);
    let mut last_json = String::new();

    for r in 0..runs {
        let mut ctx = compiler.create_context().map_err(|e| format!("{e:?}"))?;
        Engine::register_native(
            &mut ctx,
            "print",
            1,
            Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
        )
        .map_err(|e| format!("{e:?}"))?;

        let gc_events: Rc<RefCell<Vec<GcCycleStats>>> = Rc::new(RefCell::new(Vec::new()));
        let samples: Rc<RefCell<Vec<(u32, u32, usize)>>> = Rc::new(RefCell::new(Vec::new()));
        let collect_details = !no_counters && r == runs - 1;

        if collect_details {
            let origin = Instant::now();
            ctx.set_clock(Rc::new(move || origin.elapsed().as_secs_f64() * 1000.0));
            ctx.set_alloc_profiling(true);
            ctx.tier1.set_counters_enabled(true);
            let gc_ref = Rc::clone(&gc_events);
            ctx.heap.set_gc_hook(Some(Box::new(move |st| {
                gc_ref.borrow_mut().push(st);
            })));
            if sample_interval > 0 {
                ctx.set_observer(
                    Box::new(SamplingObserver {
                        samples: Rc::clone(&samples),
                    }),
                    sample_interval,
                );
            }
        }

        let cpu0 = read_cpu_ns();
        let t0 = Instant::now();
        let _ = compiler
            .run_module(&mut ctx, Arc::clone(&module))
            .map_err(|e| format!("{workload}: {e:?}"))?;
        let _ = compiler
            .poll_jobs(&mut ctx, 10_000)
            .map_err(|e| format!("{workload}: {e:?}"))?;
        let wall_ns = t0.elapsed().as_nanos();
        let cpu_ns = match (cpu0, read_cpu_ns()) {
            (Some(a), Some(b)) => b.saturating_sub(a) as u128,
            _ => 0,
        };
        wall_samples.push(wall_ns);
        cpu_samples.push(cpu_ns);

        if r == runs - 1 {
            let insns = budget.saturating_sub(ctx.last_budget_left);
            let hd = ctx.heap_diagnostics();
            let t1 = ctx.tier1.stats();
            let mem = ctx.memory_profile();

            let mut op_counts: BTreeMap<&'static str, u64> = BTreeMap::new();
            let mut pair_counts: BTreeMap<String, u64> = BTreeMap::new();
            let mut total_samples = 0u64;
            for &(mod_id, fn_idx, pc) in samples.borrow().iter() {
                if mod_id != 0 {
                    continue;
                }
                if let Some((op_name, next_name)) = decode_op_and_next(&module, fn_idx, pc) {
                    total_samples += 1;
                    *op_counts.entry(op_name).or_default() += 1;
                    *pair_counts
                        .entry(format!("{op_name} -> {next_name}"))
                        .or_default() += 1;
                }
            }
            let mut top_ops: Vec<_> = op_counts.into_iter().collect();
            top_ops.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            let top_ops_json: Vec<String> = top_ops
                .iter()
                .take(15)
                .map(|(k, v)| format!("\"{k}\":{v}"))
                .collect();

            let mut top_pairs: Vec<_> = pair_counts.into_iter().collect();
            top_pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let top_pairs_json: Vec<String> = top_pairs
                .iter()
                .take(15)
                .map(|(k, v)| format!("\"{}\":{v}", json_escape(k)))
                .collect();

            let cats_json: Vec<String> = ALL_CATEGORIES
                .iter()
                .map(|&cat| {
                    let s = mem.allocations.get(cat);
                    format!(
                        "\"{}\":{{\"count\":{},\"bytes\":{}}}",
                        cat.name(),
                        s.count,
                        s.bytes
                    )
                })
                .collect();
            let mut pauses: Vec<u64> = gc_events.borrow().iter().map(|e| e.pause_us).collect();
            pauses.sort_unstable();
            let max_pause = pauses.last().copied().unwrap_or(0);
            let p95_pause = if pauses.is_empty() {
                0
            } else {
                pauses[(pauses.len() - 1) * 95 / 100]
            };

            last_json = format!(
                "{{\"workload\":\"{workload}\",\"profile\":\"{profile}\",\"tier\":\"{tier_str}\",\
                 \"counters_enabled\":{},\"runs\":{runs},\"wall_ns_median\":{},\"cpu_ns_median\":{},\
                 \"instructions_executed\":{insns},\"sample_interval\":{sample_interval},\
                 \"total_samples\":{total_samples},\"top_opcodes\":{{{}}},\"top_pairs\":{{{}}},\
                 \"tier1\":{{\"ic_table_bytes\":{},\"peak_ic_table_bytes\":{},\"occupied_slots\":{},\
                 \"growth_events\":{},\"get_hits\":{},\"get_misses\":{},\"set_hits\":{},\"set_misses\":{},\
                 \"proto_hits\":{},\"megamorphic_sites\":{},\"loop_hits\":{}}},\
                 \"alloc_total_count\":{},\"alloc_total_bytes\":{},\"alloc_categories\":{{{}}},\
                 \"heap_allocated_bytes\":{},\"heap_peak_bytes\":{},\
                 \"gc_collections\":{},\"gc_reclaimed_bytes\":{},\"gc_total_pause_us\":{},\
                 \"gc_p95_pause_us\":{},\"gc_max_pause_us\":{}}}",
                !no_counters,
                median_u128(wall_samples.clone()),
                median_u128(cpu_samples.clone()),
                top_ops_json.join(","),
                top_pairs_json.join(","),
                t1.ic_table_bytes,
                t1.peak_ic_table_bytes,
                t1.occupied_slots,
                t1.growth_events,
                t1.get_hits,
                t1.get_misses,
                t1.set_hits,
                t1.set_misses,
                t1.proto_hits,
                t1.megamorphic_sites,
                ctx.tier1.loop_hits(),
                mem.allocations.total_allocs,
                mem.allocations.total_bytes,
                cats_json.join(","),
                hd.allocated_bytes,
                hd.peak_bytes,
                hd.total_collections,
                hd.total_reclaimed_bytes,
                mem.total_gc_pause_us,
                p95_pause,
                max_pause,
            );
        }
    }
    Ok(last_json)
}

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut profile = String::from("core");
    let mut tier = String::from("t1");
    let mut workload_filter: Option<String> = None;
    let mut no_counters = false;
    let mut runs: Option<usize> = None;
    let mut sample_interval: u64 = 257;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--profile" => {
                profile = args.get(i + 1).ok_or("falta --profile")?.clone();
                i += 2;
            }
            "--tier" => {
                tier = args.get(i + 1).ok_or("falta --tier")?.clone();
                i += 2;
            }
            "--workload" => {
                workload_filter = Some(args.get(i + 1).ok_or("falta --workload")?.clone());
                i += 2;
            }
            "--no-counters" => {
                no_counters = true;
                i += 1;
            }
            "--runs" => {
                runs = Some(
                    args.get(i + 1)
                        .ok_or("falta --runs")?
                        .parse()
                        .map_err(|e| format!("--runs inválido: {e}"))?,
                );
                i += 2;
            }
            "--sample-interval" => {
                sample_interval = args
                    .get(i + 1)
                    .ok_or("falta --sample-interval")?
                    .parse()
                    .map_err(|e| format!("--sample-interval inválido: {e}"))?;
                i += 2;
            }
            other => return Err(format!("opción desconocida: {other}")),
        }
    }
    let n_runs = runs.unwrap_or(if no_counters { 5 } else { 1 }).max(1);
    let mut rows = Vec::new();
    for w in BASE_WORKLOADS {
        if let Some(ref f) = workload_filter
            && f != w
        {
            continue;
        }
        rows.push(run_workload(
            w,
            &profile,
            &tier,
            no_counters,
            n_runs,
            sample_interval,
        )?);
    }
    println!("[\n  {}\n]", rows.join(",\n  "));
    Ok(())
}
