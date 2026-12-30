//! AD1/AD2: Auditoría de supervivencia por cohorte, escrituras inter-cohorte,
//! pausas de GC y coste de instrumentación (`gc-cohort-stats` opcional).
//! Excluye estrictamente las cuatro cargas reservadas de AF1.

use std::fs;
use std::rc::Rc;
use std::time::Instant;

#[cfg(feature = "gc-cohort-stats")]
use negu_engine::AllocCategory;
use negu_engine::{Engine, HeapConfig, Value};

const TRANSIENT_JS: &str = r#"
var acc = 0;
for (var i = 0; i < 40000; i++) {
    var o = { a: i, b: i + 1, c: "k" + (i & 31) };
    acc += o.a + o.b;
}
print(acc);
"#;

const RETAINED_JS: &str = r#"
var live = [];
for (var i = 0; i < 4000; i++) {
    live.push({ id: i, arr: [i, i + 1, i + 2], tag: "keep" + i });
}
var acc = 0;
for (var j = 0; j < 30000; j++) {
    var tmp = { x: j, y: [j, j & 7], z: "t" + (j & 15) };
    acc += tmp.x + live[j % 4000].id;
}
print(acc + ":" + live.length);
"#;

const AWAIT_100K_JS: &str = r#"
async function run() {
    var s = 0;
    for (var i = 0; i < 100000; i++) {
        s += await 1;
    }
    print(s);
}
run();
"#;

const MANY_INSTANCES_JS: &str = "var x = 1 + 2; x;";

fn pct_of(part: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        part as f64 * 100.0 / total as f64
    }
}

#[cfg(feature = "gc-cohort-stats")]
fn quantile(sorted: &[u64], p: usize) -> u64 {
    if sorted.is_empty() {
        0
    } else {
        sorted[(sorted.len() * p).div_ceil(100).saturating_sub(1)]
    }
}

fn run_single(name: &str, src: &str, heap_limit_bytes: Option<usize>) {
    let mut b = Engine::builder().instruction_budget(1_000_000_000);
    if let Some(lim) = heap_limit_bytes {
        b = b.heap_limit(lim);
    }
    let engine = b.build();
    let mut ctx = match engine.create_context() {
        Ok(c) => c,
        Err(e) => {
            println!(
                "case,{name},{},ERR_CREATE:{e:?}",
                heap_limit_bytes.unwrap_or(0) / 1024
            );
            return;
        }
    };
    let origin = Instant::now();
    ctx.heap.set_clock(Some(Rc::new(move || {
        origin.elapsed().as_secs_f64() * 1000.0
    })));
    let _ = Engine::register_native(
        &mut ctx,
        "print",
        1,
        Engine::make_host_callback(|_, _, _| Ok(Value::UNDEFINED)),
    );

    let limit_kib = heap_limit_bytes.unwrap_or(HeapConfig::default().heap_limit_bytes) / 1024;
    let t0 = Instant::now();
    let eval_res = engine
        .eval_in(&mut ctx, src)
        .and_then(|_| engine.poll_jobs(&mut ctx, 200_000));
    let wall_us = t0.elapsed().as_micros() as u64;
    let status = match eval_res {
        Ok(_) => "ok",
        Err(negu_engine::Error::OutOfMemory) => "oom",
        Err(e) => {
            println!("case,{name},{limit_kib},ERR:{e:?}");
            return;
        }
    };
    let diag = ctx.heap_diagnostics();
    let gc_total_us = ctx.heap.total_gc_pause_us();
    let gc_share = pct_of(gc_total_us, wall_us);

    #[cfg(feature = "gc-cohort-stats")]
    {
        let st = ctx.heap.cohort_stats();
        let mut pauses: Vec<u64> = st.cycles.iter().map(|c| c.pause_us).collect();
        pauses.sort_unstable();
        let yo_tot: u64 = st.cycles.iter().map(|c| c.young_objs_total).sum();
        let yo_sur: u64 = st.cycles.iter().map(|c| c.young_objs_survived).sum();
        let oo_tot: u64 = st.cycles.iter().map(|c| c.old_objs_total).sum();
        let oo_sur: u64 = st.cycles.iter().map(|c| c.old_objs_survived).sum();
        let eph: u32 = st.cycles.iter().map(|c| c.ephemeron_passes).sum();
        println!(
            "case,{name},{limit_kib},{status},{},{wall_us},{gc_total_us},{gc_share:.2},{},{},{},{},{:.2},{:.2},{:.2},{},{},{:.2},{eph},{}",
            diag.total_collections,
            quantile(&pauses, 50),
            quantile(&pauses, 95),
            quantile(&pauses, 99),
            quantile(&pauses, 100),
            pct_of(yo_sur, yo_tot),
            pct_of(st.young_str_survived, st.young_str_total),
            pct_of(oo_sur, oo_tot),
            st.total_ref_writes,
            st.old_to_young_writes,
            pct_of(st.old_to_young_writes, st.total_ref_writes),
            diag.peak_bytes,
        );
        if heap_limit_bytes.is_none() && diag.total_collections > 0 {
            for idx in 0..AllocCategory::COUNT {
                let cs = st.by_category[idx];
                if cs.young_total > 0 {
                    let cat = match idx {
                        0 => AllocCategory::Ordinary,
                        1 => AllocCategory::Array,
                        2 => AllocCategory::String,
                        3 => AllocCategory::Rope,
                        4 => AllocCategory::Function,
                        5 => AllocCategory::ClosureUpvalue,
                        6 => AllocCategory::BigInt,
                        7 => AllocCategory::Buffer,
                        8 => AllocCategory::Collection,
                        9 => AllocCategory::RegExp,
                        10 => AllocCategory::PromiseOrGenerator,
                        11 => AllocCategory::Shape,
                        12 => AllocCategory::Overflow,
                        _ => AllocCategory::Other,
                    };
                    println!(
                        "cat,{name},{},{},{},{:.2}",
                        cat.name(),
                        cs.young_total,
                        cs.young_survived,
                        pct_of(cs.young_survived, cs.young_total)
                    );
                }
            }
        }
    }
    #[cfg(not(feature = "gc-cohort-stats"))]
    {
        println!(
            "case,{name},{limit_kib},{status},{},{wall_us},{gc_total_us},{gc_share:.2},NA,NA,NA,NA,NA,NA,NA,NA,NA,NA,NA,{}",
            diag.total_collections, diag.peak_bytes,
        );
    }
}

fn run_many_instances(count: usize, shared_run: bool) {
    let engine = Engine::builder().instruction_budget(1_000_000).build();
    let nbc = if shared_run {
        Some(
            engine
                .load_nbc(&engine.compile_to_nbc(MANY_INSTANCES_JS).unwrap())
                .unwrap(),
        )
    } else {
        None
    };
    let t0 = Instant::now();
    let mut ctxs = Vec::with_capacity(count);
    let mut gc_total_us = 0u64;
    let mut gc_cycles = 0u64;
    let mut total_peak = 0usize;
    for _ in 0..count {
        let mut ctx = engine.create_context().unwrap();
        let origin = Instant::now();
        ctx.heap.set_clock(Some(Rc::new(move || {
            origin.elapsed().as_secs_f64() * 1000.0
        })));
        if let Some(m) = &nbc {
            let p = engine.install_module(&mut ctx, m.clone()).unwrap();
            let _ = engine.invoke(&mut ctx, p).unwrap();
        }
        let d = ctx.heap_diagnostics();
        gc_total_us += ctx.heap.total_gc_pause_us();
        gc_cycles += d.total_collections;
        total_peak += d.peak_bytes;
        ctxs.push(ctx);
    }
    let wall_us = t0.elapsed().as_micros() as u64;
    let label = if shared_run {
        format!("instances-{count}-shared")
    } else {
        format!("instances-{count}-empty")
    };
    std::hint::black_box(&ctxs);
    println!(
        "case,{label},0,ok,{gc_cycles},{wall_us},{gc_total_us},{:.2},NA,NA,NA,NA,NA,NA,NA,NA,NA,NA,NA,{total_peak}",
        pct_of(gc_total_us, wall_us),
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quick = args.iter().any(|a| a == "--quick");
    println!(
        "row,case,heap_limit_kib,status,cycles,wall_us,gc_total_us,gc_share_pct,pause_p50_us,pause_p95_us,pause_p99_us,pause_max_us,young_obj_surv_pct,young_str_surv_pct,old_obj_surv_pct,total_ref_writes,old_to_young_writes,old_to_young_pct,ephemeron_passes,peak_bytes"
    );

    let load = |w: &str| fs::read_to_string(format!("benchmarks/workloads/{w}.js")).unwrap();
    let startup_js = load("startup");
    let obj_js = load("object-shapes");
    let arr_js = load("array-ops");
    let rich_js = load("richards");
    let db_js = load("deltablue");
    let app_js = load("app-bundle");
    let json_js = load("json-roundtrip");
    let plug_js = load("plugin-sandbox");

    run_single("startup", &startup_js, None);
    run_many_instances(50, false);
    run_many_instances(50, true);
    run_many_instances(100, false);
    run_many_instances(100, true);

    for (name, src) in [
        ("object-shapes", obj_js.as_str()),
        ("array-ops", arr_js.as_str()),
        ("richards", rich_js.as_str()),
        ("deltablue", db_js.as_str()),
        ("app-bundle", app_js.as_str()),
        ("json-roundtrip", json_js.as_str()),
        ("plugin-sandbox", plug_js.as_str()),
        ("gc-transient", TRANSIENT_JS),
        ("gc-retained", RETAINED_JS),
        ("await-100k", AWAIT_100K_JS),
    ] {
        run_single(name, src, None);
    }

    if !quick {
        for lim in [512 * 1024, 1024 * 1024, 2 * 1024 * 1024] {
            for (name, src) in [
                ("gc-transient", TRANSIENT_JS),
                ("gc-retained", RETAINED_JS),
                ("object-shapes", obj_js.as_str()),
                ("array-ops", arr_js.as_str()),
                ("json-roundtrip", json_js.as_str()),
                ("plugin-sandbox", plug_js.as_str()),
                ("deltablue", db_js.as_str()),
            ] {
                run_single(name, src, Some(lim));
            }
        }
    }
}
