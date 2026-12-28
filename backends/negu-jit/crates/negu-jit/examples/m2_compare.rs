//! Comparativa reproducible `M2` (`ADR-0081`): `baseline-x64` frente a
//! `cranelift-inproc` (con `--features cranelift-bench`) y control `T1`.
//!
//! Emite JSON estructurado por stdout y tabla legible por stderr.

use std::hint::black_box;
use std::time::Instant;

use negu_bytecode::{AtomEntry, NO_ATOM, VerifiedModule, decode_and_verify};
use negu_compiler::{CompileOptions, compile_to_nbc};
use negu_engine::{Engine, ExecutionTier, Value};
use negu_jit::{JitConfig, JitEngine, JitOutcome, analyze_module_eligibility};

const SUITE_JS: &str = r#"
function add1(x) {
    return x + 1;
}
function sumLoop(n) {
    let i = 0;
    let s = 0;
    while (i < n) {
        s = s + i;
        i = i + 1;
    }
    return s;
}
function gcd(a, b) {
    while (b !== 0) {
        let t = a % b;
        a = b;
        b = t;
    }
    return a;
}
function collatz(n) {
    let steps = 0;
    while (n !== 1) {
        if ((n % 2) === 0) {
            n = n / 2;
        } else {
            n = n * 3 + 1;
        }
        steps = steps + 1;
    }
    return steps;
}
function arithMix(a, b) {
    let x = a + b;
    x = x - 7;
    x = x * 3;
    x = x % 1009;
    let y = (a & b) | ((a ^ b) << 1);
    y = (y >> 2) + (~b);
    let neg = -x;
    let cmp = (x <= y) && (a !== b);
    return cmp ? neg : a;
}
"#;

struct BenchCase {
    name: &'static str,
    args: &'static [i32],
    call_js: &'static str,
    expected_i32: i32,
}

const CASES: &[BenchCase] = &[
    BenchCase {
        name: "add1",
        args: &[41],
        call_js: "add1(41)",
        expected_i32: 42,
    },
    BenchCase {
        name: "sumLoop",
        args: &[1000],
        call_js: "sumLoop(1000)",
        expected_i32: 499500,
    },
    BenchCase {
        name: "gcd",
        args: &[1071, 462],
        call_js: "gcd(1071, 462)",
        expected_i32: 21,
    },
    BenchCase {
        name: "collatz",
        args: &[77031],
        call_js: "collatz(77031)",
        expected_i32: 350,
    },
    BenchCase {
        name: "arithMix",
        args: &[12345, 6789],
        call_js: "arithMix(12345, 6789)",
        expected_i32: 12345,
    },
];

fn find_fn_idx(module: &VerifiedModule, name: &str) -> u32 {
    module
        .functions()
        .iter()
        .enumerate()
        .find_map(|(i, fd)| {
            if fd.name_atom == NO_ATOM {
                return None;
            }
            match &module.atoms()[fd.name_atom as usize] {
                AtomEntry::Latin1(bytes) if bytes.as_ref() == name.as_bytes() => Some(i as u32),
                _ => None,
            }
        })
        .expect("función no encontrada")
}

#[derive(Clone, Copy)]
struct Dist {
    median_ns: u64,
    p95_ns: u64,
    min_ns: u64,
    max_ns: u64,
}

fn summarize(samples: &mut [u64]) -> Dist {
    samples.sort_unstable();
    let n = samples.len();
    let median_ns = if n % 2 == 1 {
        samples[n / 2]
    } else {
        (samples[n / 2 - 1] + samples[n / 2]) / 2
    };
    let p95_idx = ((n - 1) * 95) / 100;
    Dist {
        median_ns,
        p95_ns: samples[p95_idx],
        min_ns: samples[0],
        max_ns: samples[n - 1],
    }
}

fn bench_jit_backend(
    module: &VerifiedModule,
    backend_label: &str,
    compile_iters: usize,
    exec_iters: usize,
    use_cranelift: Option<&str>,
) -> String {
    let mut rows = Vec::new();
    eprintln!("\n=== Backend: {backend_label} ===");
    for case in CASES {
        let fn_idx = find_fn_idx(module, case.name);
        let fd = &module.functions()[fn_idx as usize];

        let mut compile_samples = Vec::with_capacity(compile_iters);
        let mut last_code_bytes = 0usize;
        let mut last_mapped_bytes = 0usize;
        let mut last_meta_bytes = 0usize;
        for _ in 0..compile_iters {
            let mut eng = JitEngine::new(JitConfig {
                enabled: true,
                ..JitConfig::default()
            });
            let t0 = Instant::now();
            let id = match use_cranelift {
                None => eng.compile_function(module, fn_idx).expect("compile"),
                Some(opt) => {
                    #[cfg(feature = "cranelift-bench")]
                    {
                        eng.compile_function_cranelift(module, fn_idx, opt)
                            .expect("compile cranelift")
                    }
                    #[cfg(not(feature = "cranelift-bench"))]
                    {
                        let _ = opt;
                        unreachable!()
                    }
                }
            };
            let dt = t0.elapsed().as_nanos() as u64;
            compile_samples.push(dt);
            last_code_bytes = eng.compiled_code_len(id).unwrap_or(0);
            last_mapped_bytes = eng.compiled_mapped_len(id).unwrap_or(0);
            last_meta_bytes = eng.stats().metadata_bytes_used;
        }
        let cdist = summarize(&mut compile_samples);

        let mut eng = JitEngine::new(JitConfig {
            enabled: true,
            ..JitConfig::default()
        });
        let id = match use_cranelift {
            None => eng.compile_function(module, fn_idx).expect("compile"),
            Some(opt) => {
                #[cfg(feature = "cranelift-bench")]
                {
                    eng.compile_function_cranelift(module, fn_idx, opt)
                        .expect("compile cranelift")
                }
                #[cfg(not(feature = "cranelift-bench"))]
                {
                    let _ = opt;
                    unreachable!()
                }
            }
        };

        let mut regs = vec![Value::UNDEFINED.raw_bits(); fd.frame_size as usize];
        for _ in 0..20 {
            regs.fill(Value::UNDEFINED.raw_bits());
            for (i, &arg) in case.args.iter().enumerate() {
                regs[i] = Value::from_int32(arg).raw_bits();
            }
            let mut acc = Value::UNDEFINED.raw_bits();
            let mut bud = 1_000_000u64;
            let out = eng
                .execute(id, &mut regs, &mut acc, &mut bud, None)
                .expect("warmup");
            let JitOutcome::Return(v) = out else {
                panic!("deopt inesperado en {}", case.name);
            };
            assert_eq!(v.as_int32(), Some(case.expected_i32), "{}", case.name);
        }

        let mut exec_samples = Vec::with_capacity(exec_iters);
        for _ in 0..exec_iters {
            regs.fill(Value::UNDEFINED.raw_bits());
            for (i, &arg) in case.args.iter().enumerate() {
                regs[i] = Value::from_int32(arg).raw_bits();
            }
            let mut acc = Value::UNDEFINED.raw_bits();
            let mut bud = 1_000_000u64;
            let t0 = Instant::now();
            let out = eng
                .execute(
                    id,
                    black_box(&mut regs),
                    black_box(&mut acc),
                    black_box(&mut bud),
                    None,
                )
                .expect("exec");
            let dt = t0.elapsed().as_nanos() as u64;
            black_box(&out);
            let JitOutcome::Return(v) = out else {
                panic!("deopt inesperado en {}", case.name);
            };
            assert_eq!(v.as_int32(), Some(case.expected_i32), "{}", case.name);
            exec_samples.push(dt);
        }
        let edist = summarize(&mut exec_samples);

        eprintln!(
            "  {:10} compile_med={:8.2} us (p95={:8.2} us)  code={:4} B  mapped={:4} B  meta={:4} B  exec_med={:7} ns (p95={:7} ns)",
            case.name,
            cdist.median_ns as f64 / 1000.0,
            cdist.p95_ns as f64 / 1000.0,
            last_code_bytes,
            last_mapped_bytes,
            last_meta_bytes,
            edist.median_ns,
            edist.p95_ns
        );

        rows.push(format!(
            concat!(
                "      {{\"fn\": \"{}\", \"bytecode_bytes\": {}, \"frame_size\": {}, ",
                "\"code_bytes\": {}, \"mapped_bytes\": {}, \"metadata_bytes\": {}, ",
                "\"compile_median_ns\": {}, \"compile_p95_ns\": {}, \"compile_min_ns\": {}, \"compile_max_ns\": {}, ",
                "\"exec_median_ns\": {}, \"exec_p95_ns\": {}, \"exec_min_ns\": {}, \"exec_max_ns\": {}}}"
            ),
            case.name,
            fd.code_len,
            fd.frame_size,
            last_code_bytes,
            last_mapped_bytes,
            last_meta_bytes,
            cdist.median_ns,
            cdist.p95_ns,
            cdist.min_ns,
            cdist.max_ns,
            edist.median_ns,
            edist.p95_ns,
            edist.min_ns,
            edist.max_ns
        ));
    }
    format!(
        "    {{\n      \"backend\": \"{backend_label}\",\n      \"compile_iters\": {compile_iters},\n      \"exec_iters\": {exec_iters},\n      \"cases\": [\n{}\n      ]\n    }}",
        rows.join(",\n")
    )
}

fn bench_t1_control(exec_iters: usize) -> String {
    let mut rows = Vec::new();
    eprintln!("\n=== Control: vm-t1 (negu-engine) ===");
    for case in CASES {
        let engine = Engine::builder()
            .execution_tier(ExecutionTier::T1)
            .instruction_budget(20_000_000)
            .build();
        let mut ctx = engine.create_context().expect("ctx");
        let nbc_def = engine.compile_to_nbc(SUITE_JS).expect("compile defs");
        let mod_def = engine.load_nbc(&nbc_def).expect("verify defs");
        let p_def = engine
            .install_module(&mut ctx, mod_def)
            .expect("install defs");
        engine.invoke(&mut ctx, p_def).expect("run defs");

        let nbc_call = engine.compile_to_nbc(case.call_js).expect("compile call");
        let mod_call = engine.load_nbc(&nbc_call).expect("verify call");
        let p_call = engine
            .install_module(&mut ctx, mod_call)
            .expect("install call");

        for _ in 0..20 {
            let v = engine.invoke(&mut ctx, p_call).expect("warmup");
            assert_eq!(v.as_int32(), Some(case.expected_i32), "{}", case.name);
        }
        let mut samples = Vec::with_capacity(exec_iters);
        for _ in 0..exec_iters {
            let t0 = Instant::now();
            let v = engine.invoke(&mut ctx, p_call).expect("exec");
            let dt = t0.elapsed().as_nanos() as u64;
            black_box(v);
            assert_eq!(v.as_int32(), Some(case.expected_i32), "{}", case.name);
            samples.push(dt);
        }
        let edist = summarize(&mut samples);
        eprintln!(
            "  {:10} exec_med={:7} ns (p95={:7} ns)",
            case.name, edist.median_ns, edist.p95_ns
        );
        rows.push(format!(
            "      {{\"fn\": \"{}\", \"exec_median_ns\": {}, \"exec_p95_ns\": {}, \"exec_min_ns\": {}, \"exec_max_ns\": {}}}",
            case.name, edist.median_ns, edist.p95_ns, edist.min_ns, edist.max_ns
        ));
    }
    format!(
        "    {{\n      \"backend\": \"vm-t1\",\n      \"compile_iters\": 0,\n      \"exec_iters\": {exec_iters},\n      \"cases\": [\n{}\n      ]\n    }}",
        rows.join(",\n")
    )
}

fn main() {
    let compile_iters = 100usize;
    let exec_iters = 200usize;
    let bytes = compile_to_nbc(SUITE_JS, CompileOptions { emit_debug: false }).expect("compile");
    let module = decode_and_verify(&bytes).expect("verify");

    let mut sections = vec![bench_jit_backend(
        &module,
        "baseline-x64",
        compile_iters,
        exec_iters,
        None,
    )];
    #[cfg(feature = "cranelift-bench")]
    {
        sections.push(bench_jit_backend(
            &module,
            "cranelift-inproc-none",
            compile_iters,
            exec_iters,
            Some("none"),
        ));
        sections.push(bench_jit_backend(
            &module,
            "cranelift-inproc-speed",
            compile_iters,
            exec_iters,
            Some("speed"),
        ));
    }
    sections.push(bench_t1_control(exec_iters));

    // Reporte de elegibilidad sobre workloads reales del repositorio.
    let wl_dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../benchmarks/workloads"
    );
    let mut wl_rows = Vec::new();
    for wl in [
        "arithmetic-loop.js",
        "fibonacci.js",
        "closures.js",
        "app-bundle.js",
    ] {
        let src = std::fs::read_to_string(format!("{wl_dir}/{wl}")).expect("read workload");
        let wbytes = compile_to_nbc(&src, CompileOptions { emit_debug: false }).expect("compile");
        let wm = decode_and_verify(&wbytes).expect("verify");
        let rep = analyze_module_eligibility(&wm, JitConfig::default().limits());
        let reasons: Vec<String> = rep
            .by_reason
            .iter()
            .map(|(k, v)| format!("\"{k}\": {v}"))
            .collect();
        wl_rows.push(format!(
            "    {{\"workload\": \"{wl}\", \"total_fns\": {}, \"eligible_fns\": {}, \"eligible_pct\": {:.2}, \"reasons\": {{{}}}}}",
            rep.total_fns,
            rep.eligible_fns,
            rep.eligible_percent(),
            reasons.join(", ")
        ));
    }

    println!(
        "{{\n  \"schema_version\": 1,\n  \"arch\": \"{}\",\n  \"os\": \"{}\",\n  \"cranelift_bench\": {},\n  \"backends\": [\n{}\n  ],\n  \"workloads\": [\n{}\n  ]\n}}",
        std::env::consts::ARCH,
        std::env::consts::OS,
        cfg!(feature = "cranelift-bench"),
        sections.join(",\n"),
        wl_rows.join(",\n")
    );
}
