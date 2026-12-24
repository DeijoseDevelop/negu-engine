//! Arnés de comparación de las tres ISAs prototipo de Fase 1 (ADR-0007).
//!
//! Modos:
//!   negu-vm-bench in-process [runs]     — tabla completa (tiempo, despachos, bytes)
//!   negu-vm-bench single <vm> <carga>   — ejecución única (para medir RSS con rss-run)

use std::hint::black_box;
use std::time::Instant;

use negu_vm::proto::{BytecodeMetrics, accumulator, register, stack, workloads};

const BUDGET: usize = 50_000_000;

struct Stats {
    median_ms: f64,
    stdev_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
}

fn stats_ms(samples_ns: &[u128]) -> Stats {
    let mut ms: Vec<f64> = samples_ns.iter().map(|&ns| ns as f64 / 1e6).collect();
    ms.sort_by(f64::total_cmp);
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    let var = ms.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (ms.len() - 1).max(1) as f64;
    let pct = |p: f64| -> f64 {
        let idx = (ms.len() - 1) as f64 * p / 100.0;
        let lo = idx.floor() as usize;
        let hi = (lo + 1).min(ms.len() - 1);
        ms[lo] + (ms[hi] - ms[lo]) * (idx - lo as f64)
    };
    Stats {
        median_ms: pct(50.0),
        stdev_ms: var.sqrt(),
        p95_ms: pct(95.0),
        p99_ms: pct(99.0),
    }
}

fn measure_runs<F: FnMut() -> u64>(runs: usize, mut f: F) -> (Stats, u64) {
    let expected = black_box(f()); // warmup
    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let t0 = Instant::now();
        let out = black_box(f());
        let dt = t0.elapsed().as_nanos();
        assert_eq!(out, expected);
        samples.push(dt);
    }
    (stats_ms(&samples), expected)
}

fn fmt_row(
    workload: &str,
    vm: &str,
    st: &Stats,
    dispatches: u64,
    metrics: BytecodeMetrics,
    out: u64,
) {
    println!(
        "| {workload} | {vm} | {:.3} ms | {:.3} ms | {:.3} ms | {:.3} ms | {dispatches} | {} B | {} | {} | `{out}` |",
        st.median_ms,
        st.stdev_ms,
        st.p95_ms,
        st.p99_ms,
        metrics.code_bytes,
        metrics.const_count,
        metrics.max_frame_slots,
    );
}

fn run_in_process(runs: usize) {
    println!("# Comparativa de prototipos de VM — Fase 1 (ADR-0007)\n");
    println!(
        "- Modo: in-process (`n = {runs}`, 1 warmup, `COUNT = false` para tiempo, `COUNT = true` aparte para despachos)\n"
    );
    println!(
        "| Carga | VM | Mediana | stdev | p95 | p99 | Despachos | Bytecode | Consts | Max frame | Bits salida |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|");

    let mut total_code = [0usize; 3];
    let mut total_disp = [0u64; 3];

    for (name, module) in workloads::all_workloads() {
        let sp = stack::compile(&module);
        let rp = register::compile(&module);
        let ap = accumulator::compile(&module);

        let sd = stack::execute::<true>(&sp, BUDGET)
            .expect("stack trace")
            .dispatches;
        let rd = register::execute::<true>(&rp, BUDGET)
            .expect("register trace")
            .dispatches;
        let ad = accumulator::execute::<true>(&ap, BUDGET)
            .expect("accumulator trace")
            .dispatches;

        let sm = sp.metrics();
        let rm = rp.metrics();
        let am = ap.metrics();
        total_code[0] += sm.code_bytes;
        total_code[1] += rm.code_bytes;
        total_code[2] += am.code_bytes;
        total_disp[0] += sd;
        total_disp[1] += rd;
        total_disp[2] += ad;

        let (ss, so) = measure_runs(runs, || {
            stack::execute::<false>(&sp, BUDGET)
                .unwrap()
                .value
                .raw_bits()
        });
        let (rs, ro) = measure_runs(runs, || {
            register::execute::<false>(&rp, BUDGET)
                .unwrap()
                .value
                .raw_bits()
        });
        let (as_, ao) = measure_runs(runs, || {
            accumulator::execute::<false>(&ap, BUDGET)
                .unwrap()
                .value
                .raw_bits()
        });
        assert_eq!(so, ro);
        assert_eq!(so, ao);

        fmt_row(name, "stack", &ss, sd, sm, so);
        fmt_row(name, "register", &rs, rd, rm, ro);
        fmt_row(name, "accumulator", &as_, ad, am, ao);
    }

    println!("\n### Totales acumulados (6 cargas)");
    println!("| VM | Bytecode total | Ratio vs register | Despachos totales | Ratio vs register |");
    println!("|---|---:|---:|---:|---:|");
    let names = ["stack", "register", "accumulator"];
    for i in 0..3 {
        println!(
            "| {} | {} B | {:.2}× | {} | {:.2}× |",
            names[i],
            total_code[i],
            total_code[i] as f64 / total_code[1] as f64,
            total_disp[i],
            total_disp[i] as f64 / total_disp[1] as f64,
        );
    }
}

fn run_single(vm: &str, workload: &str) {
    let (_, module) = workloads::all_workloads()
        .into_iter()
        .find(|(n, _)| *n == workload)
        .unwrap_or_else(|| panic!("carga desconocida: {workload}"));
    let val = match vm {
        "stack" => {
            stack::execute::<false>(&stack::compile(&module), BUDGET)
                .unwrap()
                .value
        }
        "register" => {
            register::execute::<false>(&register::compile(&module), BUDGET)
                .unwrap()
                .value
        }
        "accumulator" => {
            accumulator::execute::<false>(&accumulator::compile(&module), BUDGET)
                .unwrap()
                .value
        }
        other => panic!("VM desconocida: {other}"),
    };
    println!("{}", val.as_int32().unwrap_or(0));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "in-process" => run_in_process(10),
        [mode, n] if mode == "in-process" => run_in_process(n.parse().expect("entero")),
        [mode, vm, w] if mode == "single" => run_single(vm, w),
        _ => {
            eprintln!(
                "uso: negu-vm-bench in-process [runs] | single <stack|register|accumulator> <carga>"
            );
            std::process::exit(2);
        }
    }
}
