//! AB2/AB5: Cobertura útil en cargas AC6/base/promoción (excluye las 4 cargas
//! reservadas de AF1) y ensayo multifunción bajo presupuestos ADR-0080.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use negu_bytecode::VerifiedModule;
use negu_engine::deopt::{LeafExit, LeafState, call_with_leaf};
use negu_engine::{Engine, ExecutionTier, Value};
use negu_jit::{CompiledFnId, JitConfig, JitEngine, JitOutcome, analyze_module_eligibility};

const BUDGET: usize = 500_000_000;
const THRESHOLD: u64 = 32;
const GUARD_LIMIT: u64 = 2;
const CALLS_PER_FN: usize = 128;
const ROUNDS: usize = 15;

// Solo cargas públicas/no reservadas. Las 4 cargas de AF1 permanecen selladas.
const WORKLOADS: &[(&str, &str)] = &[
    ("ac6", "json-roundtrip"),
    ("ac6", "plugin-sandbox"),
    ("base", "startup"),
    ("base", "fibonacci"),
    ("base", "arithmetic-loop"),
    ("base", "string-build"),
    ("base", "array-ops"),
    ("base", "object-shapes"),
    ("base", "closures"),
    ("base", "app-bundle"),
    ("base", "richards"),
    ("base", "deltablue"),
    ("promotion", "cold-call"),
    ("promotion", "tiny-calls"),
    ("promotion", "type-switch"),
    ("promotion", "arithmetic-calls"),
];

const MULTI_FN_STABLE_JS: &str = r#"
function sumRange(n) {
    let i = 0;
    let s = 0;
    while (i < n) {
        s = s + i;
        i = i + 1;
    }
    return s;
}
function xorMix(x, n) {
    let h = x | 0;
    let i = 0;
    while (i < n) {
        h = (h ^ ((i * 3) % 1009)) + (i & 255);
        h = h & 65535;
        i = i + 1;
    }
    return h;
}
"#;

const MULTI_FN_OVERFLOW_JS: &str = r#"
function sumRange(n) {
    let i = 0;
    let s = 0;
    while (i < n) {
        s = s + i;
        i = i + 1;
    }
    return s;
}
function mixHash(x, n) {
    let h = x | 0;
    let i = 0;
    while (i < n) {
        h = ((h << 5) - h + i) | 0;
        h = h ^ (h >>> 3);
        i = i + 1;
    }
    return h;
}
"#;

enum SlotStatus {
    Observing,
    Ready(CompiledFnId),
    Rejected,
    Unstable,
}

struct FnSlot {
    status: SlotStatus,
    completed: u64,
    work: u64,
    deopts: u64,
    first_native: Option<u64>,
    publish_ns: u64,
}

impl FnSlot {
    fn new() -> Self {
        Self {
            status: SlotStatus::Observing,
            completed: 0,
            work: 0,
            deopts: 0,
            first_native: None,
            publish_ns: 0,
        }
    }
}

struct MultiSite {
    image: Arc<VerifiedModule>,
    jit: JitEngine,
    slots: BTreeMap<u32, FnSlot>,
    threshold: u64,
    retired_bytes: usize,
    retire_ns: u64,
    execute_ns: u64,
    peak_code_bytes: usize,
    peak_meta_bytes: usize,
}

impl MultiSite {
    fn new(image: Arc<VerifiedModule>, config: JitConfig, threshold: u64) -> Self {
        Self {
            image,
            jit: JitEngine::new(config),
            slots: BTreeMap::new(),
            threshold,
            retired_bytes: 0,
            retire_ns: 0,
            execute_ns: 0,
            peak_code_bytes: 0,
            peak_meta_bytes: 0,
        }
    }

    fn enter<const TIMED: bool>(&mut self, leaf: &mut LeafState<'_>) -> LeafExit {
        if !std::ptr::eq(leaf.module, self.image.as_ref()) {
            return LeafExit::Fallback;
        }
        let fn_idx = leaf.function;
        let size = u64::from(self.image.functions()[fn_idx as usize].code_len);
        let slot = self.slots.entry(fn_idx).or_insert_with(FnSlot::new);
        if matches!(slot.status, SlotStatus::Observing)
            && slot.completed >= self.threshold
            && (self.threshold == 0 || slot.work >= 4 * size)
        {
            let t0 = Instant::now();
            slot.status = match self.jit.compile_function(leaf.module, fn_idx) {
                Ok(id) => SlotStatus::Ready(id),
                Err(_) => SlotStatus::Rejected,
            };
            slot.publish_ns = t0.elapsed().as_nanos() as u64;
            let st = self.jit.stats();
            self.peak_code_bytes = self.peak_code_bytes.max(st.code_bytes_used);
            self.peak_meta_bytes = self.peak_meta_bytes.max(st.metadata_bytes_used);
        }
        let SlotStatus::Ready(id) = slot.status else {
            return LeafExit::Fallback;
        };
        let start = TIMED.then(Instant::now);
        let outcome = match self.jit.execute(
            id,
            leaf.regs,
            &mut leaf.acc,
            &mut leaf.budget,
            Some(leaf.interrupt),
        ) {
            Ok(o) => o,
            Err(_) => {
                slot.status = SlotStatus::Unstable;
                return LeafExit::Fallback;
            }
        };
        if let Some(start) = start {
            self.execute_ns += start.elapsed().as_nanos() as u64;
        }
        slot.first_native.get_or_insert(slot.completed + 1);
        match outcome {
            JitOutcome::Return(_) => LeafExit::Return,
            JitOutcome::Interrupt { .. } => LeafExit::Interrupt,
            JitOutcome::Deopt { pc } => {
                slot.deopts += 1;
                if slot.deopts >= GUARD_LIMIT {
                    let st = self.jit.stats();
                    let before = st.code_bytes_used + st.metadata_bytes_used;
                    let start = Instant::now();
                    self.jit.retire(id).expect("generación activa");
                    self.retire_ns += start.elapsed().as_nanos() as u64;
                    let st = self.jit.stats();
                    self.retired_bytes += before - (st.code_bytes_used + st.metadata_bytes_used);
                    slot.status = SlotStatus::Unstable;
                }
                LeafExit::Resume(pc)
            }
        }
    }

    fn observe(&mut self, fn_idx: u32, cost: u64) {
        let slot = self.slots.entry(fn_idx).or_insert_with(FnSlot::new);
        slot.completed += 1;
        if matches!(slot.status, SlotStatus::Observing) {
            slot.work += cost;
        }
    }
}

fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.total_cmp(b));
    let n = vals.len();
    if n == 0 {
        0.0
    } else if n % 2 == 1 {
        vals[n / 2]
    } else {
        0.5 * (vals[n / 2 - 1] + vals[n / 2])
    }
}

fn bootstrap_ci95(pairs: &[f64]) -> (f64, f64) {
    let mut seed: u64 = 0x4142_3235_0000_0001;
    let mut next = || {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) as usize % pairs.len()
    };
    let mut buf = vec![0.0; pairs.len()];
    let mut medians = Vec::with_capacity(4000);
    for _ in 0..4000 {
        for slot in &mut buf {
            *slot = pairs[next()];
        }
        medians.push(median(&mut buf));
    }
    medians.sort_by(|a, b| a.total_cmp(b));
    (
        medians[(4000usize * 25) / 1000],
        medians[(4000usize * 975) / 1000],
    )
}

fn format_reasons(by_reason: &BTreeMap<String, usize>) -> String {
    if by_reason.is_empty() {
        return String::from("-");
    }
    by_reason
        .iter()
        .map(|(k, v)| format!("{k}:{v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn run_coverage_audit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../benchmarks/workloads");
    let limits = JitConfig::default().limits();
    println!("=== AB2: Elegibilidad MIR y cuota por carga (sin las 4 reservadas AF1) ===");
    println!(
        "group,workload,total_fns,eligible_fns,eligible_pct,total_budget,eligible_host_entry_budget,eligible_exec_pct,js_entries,js_deopts,js_native_budget,js_total_budget,compile_ns,publish_total_ns,retire_ns,retired_bytes,peak_code,peak_meta,execute_ns,invoke_ns,reasons"
    );
    for &(group, name) in WORKLOADS {
        let src = fs::read_to_string(root.join(format!("{name}.js"))).expect("read workload");
        let engine = Engine::builder()
            .execution_tier(ExecutionTier::T1)
            .instruction_budget(BUDGET)
            .build();
        let nbc = engine.compile_to_nbc(&src).expect("compile");
        let module = engine.load_nbc(&nbc).expect("verify");
        let report = analyze_module_eligibility(&module, limits);
        let run = |forced: bool| {
            let mut ctx = engine.create_context().expect("ctx");
            let output = Rc::new(RefCell::new(Vec::new()));
            let lines = output.clone();
            ctx.register_native(
                "print",
                1,
                Engine::make_host_callback(move |ctx, _, args| {
                    lines.borrow_mut().push(
                        args.iter()
                            .map(|v| ctx.format_value(*v))
                            .collect::<Vec<_>>(),
                    );
                    Ok(Value::UNDEFINED)
                }),
            )
            .expect("print");
            let site = Rc::new(RefCell::new((
                MultiSite::new(
                    module.clone(),
                    JitConfig {
                        enabled: forced,
                        ..Default::default()
                    },
                    0,
                ),
                0u64,
            )));
            if forced {
                let probe = site.clone();
                ctx.set_leaf_hook(Some(Box::new(move |leaf| {
                    let before = leaf.budget;
                    let mut state = probe.borrow_mut();
                    let exit = state.0.enter::<true>(leaf);
                    state.1 += before - leaf.budget;
                    exit
                })));
            }
            let prog = engine
                .install_module(&mut ctx, module.clone())
                .expect("install");
            let start = Instant::now();
            engine.invoke(&mut ctx, prog).expect("invoke");
            let invoke_ns = start.elapsed().as_nanos();
            ctx.set_leaf_hook(None);
            (ctx, output, site, invoke_ns)
        };
        let (mut ctx, expected, _, _) = run(false);
        let (native, actual, probe, invoke_ns) = run(true);
        assert_eq!(expected, actual, "salida de {name}");
        assert_eq!(
            ctx.last_budget_left, native.last_budget_left,
            "cuota de {name}"
        );
        let probe = probe.borrow();
        let stats = probe.0.jit.stats();
        let total_budget = BUDGET.saturating_sub(ctx.last_budget_left);

        // Para cargas de promoción de una sola función host-invocable, medimos la cuota
        // real gastada al invocar la hoja elegible desde el host.
        let (exec_total, exec_eligible) = match name {
            "cold-call" => {
                let f = ctx.get_global("addOne").expect("addOne");
                let _ = engine
                    .call_function(&mut ctx, f, Value::UNDEFINED, &[Value::from_int32(41)])
                    .expect("call");
                let c = BUDGET.saturating_sub(ctx.last_budget_left);
                (c, c)
            }
            "tiny-calls" => {
                let f = ctx.get_global("addOne").expect("addOne");
                let mut sum = 0usize;
                for i in 0..256 {
                    let _ = engine
                        .call_function(&mut ctx, f, Value::UNDEFINED, &[Value::from_int32(i)])
                        .expect("call");
                    sum += BUDGET.saturating_sub(ctx.last_budget_left);
                }
                (sum, sum)
            }
            "type-switch" => {
                let f = ctx.get_global("addOne").expect("addOne");
                let text = ctx.alloc_string_utf8("4").expect("str");
                let mut sum = 0usize;
                let mut elig = 0usize;
                for i in 0..256 {
                    let arg = if i >= 64 && i % 2 == 1 {
                        text
                    } else {
                        Value::from_int32(i)
                    };
                    let _ = engine
                        .call_function(&mut ctx, f, Value::UNDEFINED, &[arg])
                        .expect("call");
                    let c = BUDGET.saturating_sub(ctx.last_budget_left);
                    sum += c;
                    if arg.is_number() {
                        elig += c;
                    }
                }
                (sum, elig)
            }
            "arithmetic-calls" => {
                let f = ctx.get_global("sumRange").expect("sumRange");
                let mut sum = 0usize;
                for i in 0..32 {
                    let _ = engine
                        .call_function(
                            &mut ctx,
                            f,
                            Value::UNDEFINED,
                            &[Value::from_int32(i * 1000)],
                        )
                        .expect("call");
                    sum += BUDGET.saturating_sub(ctx.last_budget_left);
                }
                (sum, sum)
            }
            _ => (total_budget, 0),
        };
        let exec_pct = if exec_total == 0 {
            0.0
        } else {
            (exec_eligible as f64) * 100.0 / (exec_total as f64)
        };
        println!(
            "{group},{name},{},{},{:.1},{exec_total},{exec_eligible},{exec_pct:.1},{},{},{},{total_budget},{},{},{},{},{},{},{},{invoke_ns},{}",
            report.total_fns,
            report.eligible_fns,
            report.eligible_percent(),
            stats.native_entries,
            stats.deopt_exits,
            probe.1,
            stats.compile_time_ns,
            probe.0.slots.values().map(|s| s.publish_ns).sum::<u64>(),
            probe.0.retire_ns,
            probe.0.retired_bytes,
            probe.0.peak_code_bytes,
            probe.0.peak_meta_bytes,
            probe.0.execute_ns,
            format_reasons(&report.by_reason)
        );
    }
}

struct TrialRun {
    wall_ns: u64,
    entries: u64,
    deopts: u64,
    compiled_fns: usize,
    peak_code: usize,
    peak_meta: usize,
    publish_ns: u64,
    checksum: i64,
    budget_used: usize,
}

fn run_multi_trial(src: &str, second_fn: &str, mode: &str) -> TrialRun {
    let t_start = Instant::now();
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(BUDGET)
        .build();
    let mut ctx = engine.create_context().expect("ctx");
    let nbc = engine.compile_to_nbc(src).expect("compile");
    let module = engine.load_nbc(&nbc).expect("verify");
    let prog = engine
        .install_module(&mut ctx, module.clone())
        .expect("install");
    engine.invoke(&mut ctx, prog).expect("invoke");
    let f_sum = ctx.get_global("sumRange").expect("sumRange");
    let f_mix = ctx.get_global(second_fn).expect(second_fn);

    let active = matches!(mode, "forced" | "auto");
    let config = JitConfig {
        enabled: active,
        ..Default::default()
    };
    let mut site = MultiSite::new(module, config, if mode == "forced" { 0 } else { THRESHOLD });
    let mut checksum: i64 = 0;
    let mut budget_used: usize = 0;
    let mut sum_idx: Option<u32> = None;
    let mut mix_idx: Option<u32> = None;

    for i in 0..CALLS_PER_FN {
        let arg_n = Value::from_int32(((i % 16) + 1) as i32 * 500);
        let res_s = if mode == "t1" {
            engine
                .call_function(&mut ctx, f_sum, Value::UNDEFINED, &[arg_n])
                .expect("sumRange")
        } else {
            call_with_leaf(
                &mut ctx,
                f_sum,
                Value::UNDEFINED,
                &[arg_n],
                BUDGET,
                |leaf| {
                    sum_idx = Some(leaf.function);
                    if active {
                        site.enter::<false>(leaf)
                    } else {
                        LeafExit::Fallback
                    }
                },
            )
            .expect("sumRange leaf")
        };
        let cost_s = BUDGET - ctx.last_budget_left;
        if active && let Some(idx) = sum_idx {
            site.observe(idx, cost_s as u64);
        }
        budget_used += cost_s;
        checksum = checksum.wrapping_add(res_s.as_number().expect("num") as i64);

        let arg_x = Value::from_int32(i as i32 + 7);
        let arg_m = Value::from_int32(500);
        let res_m = if mode == "t1" {
            engine
                .call_function(&mut ctx, f_mix, Value::UNDEFINED, &[arg_x, arg_m])
                .expect("mixHash")
        } else {
            call_with_leaf(
                &mut ctx,
                f_mix,
                Value::UNDEFINED,
                &[arg_x, arg_m],
                BUDGET,
                |leaf| {
                    mix_idx = Some(leaf.function);
                    if active {
                        site.enter::<false>(leaf)
                    } else {
                        LeafExit::Fallback
                    }
                },
            )
            .expect("mixHash leaf")
        };
        let cost_m = BUDGET - ctx.last_budget_left;
        if active && let Some(idx) = mix_idx {
            site.observe(idx, cost_m as u64);
        }
        budget_used += cost_m;
        checksum = checksum.wrapping_add(res_m.as_number().expect("num") as i64);
    }

    let wall_ns = t_start.elapsed().as_nanos() as u64;
    let st = site.jit.stats();
    let publish_ns: u64 = site.slots.values().map(|s| s.publish_ns).sum();
    TrialRun {
        wall_ns,
        entries: st.native_entries,
        deopts: st.deopt_exits,
        compiled_fns: st.compiled_fns,
        peak_code: site.peak_code_bytes,
        peak_meta: site.peak_meta_bytes,
        publish_ns,
        checksum,
        budget_used,
    }
}

fn run_multi_fn_case(label: &str, src: &str, second_fn: &str) {
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(BUDGET)
        .build();
    let module = engine
        .load_nbc(&engine.compile_to_nbc(src).expect("compile"))
        .expect("verify");
    let report = analyze_module_eligibility(&module, JitConfig::default().limits());
    assert_eq!(
        report.eligible_fns, 2,
        "se esperaban 2 hojas elegibles en {label}: {:?}",
        report.by_reason
    );

    println!("\n=== AB2: Ensayo multifunción [{label}] (sumRange + {second_fn}, ADR-0080) ===");
    println!(
        "eligible_fns={}/{} rounds={ROUNDS} calls_per_fn={CALLS_PER_FN} warmup=1",
        report.eligible_fns, report.total_fns
    );
    let modes = ["t1", "off", "forced", "auto"];
    let mut walls: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    let mut stats_last: BTreeMap<&str, TrialRun> = BTreeMap::new();
    let mut ref_check: Option<(i64, usize)> = None;

    for r in 0..=ROUNDS {
        let order = [
            modes[r % 4],
            modes[(r + 1) % 4],
            modes[(r + 3) % 4],
            modes[(r + 2) % 4],
        ];
        for mode in order {
            let run = run_multi_trial(src, second_fn, mode);
            match ref_check {
                None => ref_check = Some((run.checksum, run.budget_used)),
                Some((c, b)) => {
                    assert_eq!(run.checksum, c, "checksum divergente en {mode}");
                    assert_eq!(run.budget_used, b, "cuota divergente en {mode}");
                }
            }
            if r > 0 {
                walls.entry(mode).or_default().push(run.wall_ns as f64);
                stats_last.insert(mode, run);
            }
        }
    }

    let t1_vec = walls["t1"].clone();
    println!(
        "mode,median_wall_us,saving_pct,ci95_low_pct,ci95_high_pct,entries,deopts,compiled_fns,code_bytes,meta_bytes,publish_us,checksum,budget_used"
    );
    for mode in modes {
        let mut v = walls[mode].clone();
        eprintln!("{label},{mode},wall_ns,{v:?}");
        let med_us = median(&mut v) / 1000.0;
        let (sav, lo, hi) = if mode == "t1" {
            (0.0, 0.0, 0.0)
        } else {
            let mut pairs: Vec<f64> = t1_vec
                .iter()
                .zip(walls[mode].iter())
                .map(|(a, b)| 100.0 * (a - b) / a)
                .collect();
            let s = median(&mut pairs);
            let (l, h) = bootstrap_ci95(&pairs);
            (s, l, h)
        };
        let last = &stats_last[mode];
        println!(
            "{mode},{med_us:.1},{sav:.2},{lo:.2},{hi:.2},{},{},{},{},{},{:.1},{},{}",
            last.entries,
            last.deopts,
            last.compiled_fns,
            last.peak_code,
            last.peak_meta,
            last.publish_ns as f64 / 1000.0,
            last.checksum,
            last.budget_used
        );
    }
}

fn main() {
    run_coverage_audit();
    run_multi_fn_case("stable-i32", MULTI_FN_STABLE_JS, "xorMix");
    run_multi_fn_case("overflow-retire-one", MULTI_FN_OVERFLOW_JS, "mixHash");
}
