//! Pruebas de integración del piloto T2 (`ADR-0081`, Etapa M):
//! - Ejecución nativa real (`native_entries > 0`).
//! - Paridad exacta de resultado y presupuesto frente a T0 y T1.
//! - Guardias de desoptimización en PC exacto sin corrupción de estado.
//! - Límites de `JitConfig` y elegibilidad sobre cargas reales.

use core::sync::atomic::AtomicBool;
use std::fs;

use negu_bytecode::{AtomEntry, NO_ATOM, VerifiedModule, decode_and_verify};
use negu_compiler::{CompileOptions, compile_to_nbc};
use negu_engine::{Engine, Error, ExecutionTier, Value};
use negu_jit::{
    JitBackendKind, JitConfig, JitEngine, JitError, JitOutcome, analyze_module_eligibility,
};

const PILOT_JS: &str = r#"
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
    let pos = +a;
    let cmp = (x <= y) && (a !== b) && (a > 0) && (b >= 0);
    let z = cmp ? neg : pos;
    let nu = null;
    let fb = nu ?? 42;
    let t = z + fb;
    let c = t;
    c = c + (t === 0 ? 1 : 0);
    return (!false) ? c : 0;
}
function incDecTest(a) {
    let x = a;
    let prev = x++;
    let prev2 = x--;
    return prev + prev2 + x;
}
function shiftTest(a, b) {
    return (a >>> b) + (a << 2) + (a >> 1);
}
function nullishTest(x) {
    return x ?? 99;
}
function condTest(x) {
    if (x) {
        return 10;
    }
    return 20;
}
"#;

fn compile_verified(src: &str) -> VerifiedModule {
    let bytes = compile_to_nbc(src, CompileOptions { emit_debug: false }).expect("compile");
    decode_and_verify(&bytes).expect("verify")
}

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
        .unwrap_or_else(|| panic!("función no encontrada: {name}"))
}

fn eval_vm(src: &str, call_expr: &str, tier: ExecutionTier) -> Value {
    let full = format!("{src}\n{call_expr};\n");
    let engine = Engine::builder()
        .execution_tier(tier)
        .instruction_budget(20_000_000)
        .build();
    let mut ctx = engine.create_context().expect("context");
    let nbc = engine.compile_to_nbc(&full).expect("compile");
    let verified = engine.load_nbc(&nbc).expect("verify");
    let prog = engine.install_module(&mut ctx, verified).expect("install");
    engine.invoke(&mut ctx, prog).expect("invoke")
}

fn min_budget_for_call(src: &str, call_expr: &str, tier: ExecutionTier) -> usize {
    let full = format!("{src}\n{call_expr};\n");
    let probe = Engine::builder()
        .execution_tier(tier)
        .instruction_budget(500_000)
        .build();
    let nbc = probe.compile_to_nbc(&full).expect("compile");
    let verified = probe.load_nbc(&nbc).expect("verify");

    let mut lo = 1usize;
    let mut hi = 200_000usize;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let engine = Engine::builder()
            .execution_tier(tier)
            .instruction_budget(mid)
            .build();
        let mut ctx = engine.create_context().expect("context");
        let prog = engine
            .install_module(&mut ctx, verified.clone())
            .expect("install");
        match engine.invoke(&mut ctx, prog) {
            Ok(_) => hi = mid,
            Err(Error::BudgetExceeded) => lo = mid + 1,
            Err(other) => panic!("error inesperado en búsqueda de presupuesto: {other:?}"),
        }
    }
    lo
}

fn run_jit_call(
    jit: &mut JitEngine,
    module: &VerifiedModule,
    fn_idx: u32,
    args: &[Value],
    budget: u64,
    interrupt: Option<&AtomicBool>,
    use_cranelift: Option<&str>,
) -> (negu_jit::CompiledFnId, JitOutcome, Vec<u64>, u64, u64) {
    let fd = &module.functions()[fn_idx as usize];
    let id = match use_cranelift {
        None => jit.compile_function(module, fn_idx).expect("compile jit"),
        Some(opt) => {
            #[cfg(feature = "cranelift-bench")]
            {
                jit.compile_function_cranelift(module, fn_idx, opt)
                    .expect("compile cranelift")
            }
            #[cfg(not(feature = "cranelift-bench"))]
            {
                let _ = opt;
                unreachable!("cranelift-bench no habilitado")
            }
        }
    };
    let mut regs = vec![Value::UNDEFINED.raw_bits(); fd.frame_size as usize];
    for (i, &arg) in args.iter().enumerate() {
        regs[i] = arg.raw_bits();
    }
    let mut acc = Value::UNDEFINED.raw_bits();
    let mut rem = budget;
    let out = jit
        .execute(id, &mut regs, &mut acc, &mut rem, interrupt)
        .expect("execute");
    (id, out, regs, acc, rem)
}

fn assert_pilot_parity(use_cranelift: Option<&str>, expected_backend: JitBackendKind) {
    let module = compile_verified(PILOT_JS);
    let cases: &[(&str, &[Value], &str)] = &[
        ("add1", &[Value::from_int32(41)], "add1(41)"),
        ("add1", &[Value::from_int32(-10)], "add1(-10)"),
        ("sumLoop", &[Value::from_int32(100)], "sumLoop(100)"),
        ("sumLoop", &[Value::from_int32(0)], "sumLoop(0)"),
        (
            "gcd",
            &[Value::from_int32(1071), Value::from_int32(462)],
            "gcd(1071, 462)",
        ),
        ("collatz", &[Value::from_int32(27)], "collatz(27)"),
        (
            "arithMix",
            &[Value::from_int32(12345), Value::from_int32(6789)],
            "arithMix(12345, 6789)",
        ),
        ("incDecTest", &[Value::from_int32(7)], "incDecTest(7)"),
        (
            "shiftTest",
            &[Value::from_int32(123), Value::from_int32(2)],
            "shiftTest(123, 2)",
        ),
        ("nullishTest", &[Value::NULL], "nullishTest(null)"),
        ("nullishTest", &[Value::UNDEFINED], "nullishTest(undefined)"),
        ("nullishTest", &[Value::from_int32(7)], "nullishTest(7)"),
        ("condTest", &[Value::from_int32(0)], "condTest(0)"),
        ("condTest", &[Value::from_int32(5)], "condTest(5)"),
        ("condTest", &[Value::TRUE], "condTest(true)"),
        ("condTest", &[Value::FALSE], "condTest(false)"),
        ("condTest", &[Value::NULL], "condTest(null)"),
    ];

    let mut jit = JitEngine::new(JitConfig {
        enabled: true,
        ..JitConfig::default()
    });
    for &(name, args, expr) in cases {
        let fn_idx = find_fn_idx(&module, name);
        let t0_val = eval_vm(PILOT_JS, expr, ExecutionTier::T0);
        let t1_val = eval_vm(PILOT_JS, expr, ExecutionTier::T1);
        assert_eq!(t0_val.raw_bits(), t1_val.raw_bits(), "T0!=T1 en {expr}");

        let (id, out, _regs, _acc, rem) = run_jit_call(
            &mut jit,
            &module,
            fn_idx,
            args,
            1_000_000,
            None,
            use_cranelift,
        );
        match out {
            JitOutcome::Return(v) => {
                assert_eq!(
                    v.raw_bits(),
                    t0_val.raw_bits(),
                    "divergencia en {expr}: jit={v:?} t0={t0_val:?}"
                );
                assert!(rem < 1_000_000, "no se cobró presupuesto en {expr}");
            }
            other => panic!("salida inesperada en {expr}: {other:?}"),
        }
        assert_eq!(jit.compiled_backend(id), Some(expected_backend));
    }
    assert!(jit.stats().native_entries >= cases.len() as u64);
    assert_eq!(jit.stats().deopt_exits, 0);
    assert_eq!(jit.stats().interrupt_exits, 0);

    // Comprobar delta exacto de presupuesto en bucle frente a T0.
    let fn_sum = find_fn_idx(&module, "sumLoop");
    let (_, _, _, _, rem_10) = run_jit_call(
        &mut jit,
        &module,
        fn_sum,
        &[Value::from_int32(10)],
        100_000,
        None,
        use_cranelift,
    );
    let (_, _, _, _, rem_20) = run_jit_call(
        &mut jit,
        &module,
        fn_sum,
        &[Value::from_int32(20)],
        100_000,
        None,
        use_cranelift,
    );
    let jit_delta = (100_000 - rem_20) - (100_000 - rem_10);
    let vm_delta = (min_budget_for_call(PILOT_JS, "sumLoop(20)", ExecutionTier::T0)
        - min_budget_for_call(PILOT_JS, "sumLoop(10)", ExecutionTier::T0))
        as u64;
    assert_eq!(
        jit_delta, vm_delta,
        "delta de presupuesto distinto en sumLoop ({expected_backend:?})"
    );
}

#[test]
fn baseline_executes_natively_and_matches_t0_t1() {
    assert_pilot_parity(
        None,
        if cfg!(target_arch = "aarch64") {
            JitBackendKind::BaselineAarch64
        } else {
            JitBackendKind::BaselineX64
        },
    );
}

#[cfg(feature = "cranelift-bench")]
#[test]
fn cranelift_inproc_matches_t0_t1() {
    assert_pilot_parity(Some("none"), JitBackendKind::CraneliftInProc);
    assert_pilot_parity(Some("speed"), JitBackendKind::CraneliftInProc);
}

#[test]
fn deopt_guards_preserve_exact_pc_regs_and_budget() {
    let src = r#"
function addOne(x) { return x + 1; }
function mulPair(a, b) { return a * b; }
function negOne(x) { return -x; }
function remPair(a, b) { return a % b; }
function divPair(a, b) { return a / b; }
function ushrPair(a, b) { return a >>> b; }
function incOne(x) { return x++; }
function sumLoop(n) {
    let i = 0;
    let s = 0;
    while (i < n) {
        s = s + i;
        i = i + 1;
    }
    return s;
}
"#;
    let m = compile_verified(src);
    let mut jit = JitEngine::new(JitConfig {
        enabled: true,
        ..JitConfig::default()
    });

    // `"4"` simulado como etiqueta string (no i32) debe hacer deopt sin mutar `r0`.
    let fake_str = Value::from_string(negu_runtime::StringHandle(7)).raw_bits();
    let f_add = find_fn_idx(&m, "addOne");
    let (_, out, regs, acc, rem) = run_jit_call(
        &mut jit,
        &m,
        f_add,
        &[Value::from_raw_bits_internal(fake_str)],
        1000,
        None,
        None,
    );
    assert!(
        matches!(out, JitOutcome::Deopt { pc } if pc > 0),
        "out={out:?}"
    );
    assert_eq!(regs[0], fake_str);
    assert_eq!(acc, fake_str);
    assert!(rem < 1000 && rem > 990, "rem={rem}");

    // Overflow i32: 2147483647 + 1.
    let (_, out, _, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_add,
        &[Value::from_int32(i32::MAX)],
        1000,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));

    // `-0.0` en `0 * -1`, `-0`, `-4 % 2`.
    let f_mul = find_fn_idx(&m, "mulPair");
    let (_, out, _, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_mul,
        &[Value::from_int32(0), Value::from_int32(-1)],
        1000,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));

    let f_neg = find_fn_idx(&m, "negOne");
    let (_, out, _, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_neg,
        &[Value::from_int32(0)],
        1000,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));

    let f_rem = find_fn_idx(&m, "remPair");
    let (_, out, _, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_rem,
        &[Value::from_int32(-4), Value::from_int32(2)],
        1000,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));

    // División no exacta `5 / 2`.
    let f_div = find_fn_idx(&m, "divPair");
    let (_, out, _, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_div,
        &[Value::from_int32(5), Value::from_int32(2)],
        1000,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));

    // `USHR` con bit 31 activo: `-1 >>> 0`.
    let f_ushr = find_fn_idx(&m, "ushrPair");
    let (_, out, _, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_ushr,
        &[Value::from_int32(-1), Value::from_int32(0)],
        1000,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));

    // `INC` en overflow no debe mutar `regs[r]` antes de hacer deopt.
    let f_inc = find_fn_idx(&m, "incOne");
    let (_, out, regs_inc, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_inc,
        &[Value::from_int32(i32::MAX)],
        1000,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));
    assert_eq!(regs_inc[0], Value::from_int32(i32::MAX).raw_bits());

    // Presupuesto insuficiente en medio de bucle -> deopt al inicio de un bloque.
    let f_sum = find_fn_idx(&m, "sumLoop");
    let (_, out, _, _, rem_bud) = run_jit_call(
        &mut jit,
        &m,
        f_sum,
        &[Value::from_int32(100)],
        12,
        None,
        None,
    );
    assert!(matches!(out, JitOutcome::Deopt { .. }));
    assert!(rem_bud < 12);

    // Interrupción cooperativa en back-edge.
    let flag = AtomicBool::new(true);
    let (_, out, _, _, _) = run_jit_call(
        &mut jit,
        &m,
        f_sum,
        &[Value::from_int32(100)],
        100_000,
        Some(&flag),
        None,
    );
    assert!(matches!(out, JitOutcome::Interrupt { .. }), "out={out:?}");
    assert_eq!(jit.stats().interrupt_exits, 1);
}

#[test]
fn enforces_jit_config_limits() {
    let m = compile_verified("function add1(x) { return x + 1; } add1(1);");
    let f = find_fn_idx(&m, "add1");

    let mut disabled = JitEngine::new(JitConfig::default());
    assert_eq!(disabled.compile_function(&m, f), Err(JitError::Disabled));

    let mut one_fn = JitEngine::new(JitConfig {
        enabled: true,
        max_compiled_functions: 1,
        ..JitConfig::default()
    });
    assert!(one_fn.compile_function(&m, f).is_ok());
    assert_eq!(
        one_fn.compile_function(&m, f),
        Err(JitError::FunctionLimitExceeded)
    );

    let mut tiny_code = JitEngine::new(JitConfig {
        enabled: true,
        max_code_bytes: 1024,
        ..JitConfig::default()
    });
    assert_eq!(
        tiny_code.compile_function(&m, f),
        Err(JitError::CodeBudgetExceeded)
    );
}

#[test]
fn reports_eligibility_on_real_workloads() {
    let base = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../benchmarks/workloads"
    );
    for name in [
        "arithmetic-loop.js",
        "fibonacci.js",
        "closures.js",
        "app-bundle.js",
    ] {
        let src = fs::read_to_string(format!("{base}/{name}")).expect("read workload");
        let m = compile_verified(&src);
        let report = analyze_module_eligibility(&m, JitConfig::default().limits());
        assert!(report.total_fns >= 1, "{name}");
        assert_eq!(
            report.total_fns,
            report.eligible_fns + report.ineligible_fns
        );
        let pct = report.eligible_percent();
        assert!((0.0..=100.0).contains(&pct), "{name}: {pct}");
        eprintln!(
            "eligibility {name}: {}/{} ({pct:.1}%) reasons={:?}",
            report.eligible_fns, report.total_fns, report.by_reason
        );
    }
}

#[test]
fn retired_and_foreign_ids_never_alias_live_code() {
    let module = compile_verified(PILOT_JS);
    let idx = find_fn_idx(&module, "add1");
    let config = JitConfig {
        enabled: true,
        ..Default::default()
    };
    let mut jit = JitEngine::new(config);
    let stale = jit.compile_function(&module, idx).unwrap();
    jit.retire_all();
    let live = jit.compile_function(&module, idx).unwrap();
    let foreign = JitEngine::new(config)
        .compile_function(&module, idx)
        .unwrap();
    for id in [stale, foreign] {
        assert_ne!(id, live);
        assert!(jit.pc_map(id).is_none());
        assert!(matches!(
            jit.execute(id, &mut [0; 64], &mut 0, &mut 50, None),
            Err(JitError::InvalidFunctionId)
        ));
    }
}

#[test]
fn retiring_one_generation_preserves_its_neighbours_and_reuses_budget() {
    let module = compile_verified(PILOT_JS);
    let idx = find_fn_idx(&module, "add1");
    let cfg = JitConfig {
        enabled: true,
        max_compiled_functions: 2,
        ..Default::default()
    };
    let mut jit = JitEngine::new(cfg);
    let mut old = jit.compile_function(&module, idx).unwrap();
    let keep = jit.compile_function(&module, idx).unwrap();
    let code = jit.stats().code_bytes_used;
    let meta = jit.stats().metadata_bytes_used;
    let foreign = JitEngine::new(cfg).compile_function(&module, idx).unwrap();
    assert_eq!(jit.retire(foreign), Err(JitError::InvalidFunctionId));
    for _ in 0..32 {
        jit.retire(old).unwrap();
        assert_eq!(jit.stats().compiled_fns, 1);
        assert_eq!(jit.stats().code_bytes_used, code / 2);
        assert!(jit.stats().metadata_bytes_used < meta);
        assert!(jit.pc_map(keep).is_some());
        let new = jit.compile_function(&module, idx).unwrap();
        assert_eq!(jit.retire(old), Err(JitError::InvalidFunctionId));
        assert!(matches!(
            jit.execute(old, &mut [0; 64], &mut 0, &mut 50, None),
            Err(JitError::InvalidFunctionId)
        ));
        assert_eq!(jit.stats().metadata_bytes_used, meta);
        assert_eq!(jit.stats().code_bytes_used, code);
        old = new;
    }
    jit.retire(old).unwrap();
    jit.retire(keep).unwrap();
    assert_eq!(jit.stats().metadata_bytes_used, 0);
    assert_eq!(jit.stats().code_bytes_used, 0);

    for (max_code_bytes, max_metadata_bytes, reason) in [
        (code, cfg.max_metadata_bytes, JitError::CodeBudgetExceeded),
        (cfg.max_code_bytes, meta, JitError::MetadataBudgetExceeded),
    ] {
        let mut limited = JitEngine::new(JitConfig {
            max_compiled_functions: 3,
            max_code_bytes,
            max_metadata_bytes,
            ..cfg
        });
        let first = limited.compile_function(&module, idx).unwrap();
        let second = limited.compile_function(&module, idx).unwrap();
        assert_eq!(limited.compile_function(&module, idx), Err(reason));
        limited.retire(first).unwrap();
        let third = limited.compile_function(&module, idx).unwrap();
        assert!(limited.pc_map(second).is_some());
        assert!(limited.pc_map(third).is_some());
        assert_eq!(limited.stats().code_bytes_used, code);
        assert_eq!(limited.stats().metadata_bytes_used, meta);
    }
}

#[test]
fn publication_pressure_and_maps() {
    let module = compile_verified(PILOT_JS);
    let idx = find_fn_idx(&module, "sumLoop");
    let config = JitConfig {
        enabled: true,
        max_compiled_functions: 1,
        ..Default::default()
    };
    let mir = negu_jit_mir::lower_function(&module, idx, config.limits());
    let mut jit = JitEngine::new(config);
    for cycle in 0..128 {
        let id = jit.compile_function(&module, idx).unwrap();
        if cycle == 0 {
            assert_eq!(jit.require_native_entry(), Err(JitError::NeverEntered));
        }
        let map = jit.pc_map(id).unwrap();
        if cycle == 0 {
            let points = jit.safepoints(id).unwrap().len();
            let old_payload = 8 * map.len() + std::mem::size_of_val(jit.safepoints(id).unwrap());
            eprintln!(
                "sumLoop pc={} points={} previous_payload={} retained={} mapped={} scratch_bound={}",
                map.len(),
                points,
                old_payload,
                jit.stats().metadata_bytes_used,
                jit.stats().code_bytes_used,
                jit.stats().peak_scratch_estimate
            );
        }
        assert_eq!(map.len(), mir.inst_count());
        assert!(
            map.windows(2)
                .all(|w| w[0].native_offset < w[1].native_offset)
        );
        for (entry, inst) in map.iter().zip(mir.blocks.iter().flat_map(|b| &b.insts)) {
            assert!((entry.native_offset as usize) < jit.compiled_code_len(id).unwrap());
            assert_eq!(
                (entry.bc_pc, entry.completed_in_block, entry.live_regs_mask),
                (inst.pc, inst.idx_in_block, mir.live_regs_mask)
            );
        }
        assert_eq!(
            jit.compile_function(&module, idx),
            Err(JitError::FunctionLimitExceeded)
        );
        let mut regs = [Value::UNDEFINED.raw_bits(); 64];
        regs[0] = Value::from_int32(10).raw_bits();
        assert!(
            matches!(jit.execute(id,&mut regs,&mut 0,&mut 500,None),Ok(JitOutcome::Return(v)) if v.raw_bits()==Value::from_int32(45).raw_bits())
        );
        jit.require_native_entry().unwrap();
        jit.retire_all();
        let stats = jit.stats();
        assert_eq!(
            (
                stats.compiled_fns,
                stats.code_bytes_used,
                stats.metadata_bytes_used
            ),
            (0, 0, 0)
        );
    }
    assert_eq!(jit.stats().native_entries, 128);
}

#[test]
fn optional_budget_failures_stop_retries() {
    let module = compile_verified(PILOT_JS);
    let idx = find_fn_idx(&module, "add1");
    let base = JitConfig {
        enabled: true,
        ..Default::default()
    };
    for (config, err) in [
        (
            JitConfig {
                max_code_bytes: 1,
                ..base
            },
            JitError::CodeBudgetExceeded,
        ),
        (
            JitConfig {
                max_metadata_bytes: 1,
                ..base
            },
            JitError::MetadataBudgetExceeded,
        ),
        (
            JitConfig {
                max_scratch_bytes: 1,
                ..base
            },
            JitError::ScratchBudgetExceeded,
        ),
    ] {
        let mut jit = JitEngine::new(config);
        for _ in 0..20 {
            assert_eq!(jit.compile_function(&module, idx), Err(err.clone()));
        }
        assert_eq!(jit.require_native_entry(), Err(err));
        assert!(jit.stats().compile_attempts <= 1);
        assert_eq!(jit.stats().compiled_fns, 0);
    }
}

#[test]
fn promotion_controls_distinguish_eligible_leaves_from_one_shot_code() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../benchmarks/workloads");
    for (name, leaf) in [
        ("arithmetic-loop", None),
        ("fibonacci", None),
        ("arithmetic-calls", Some("sumRange")),
        ("cold-call", Some("addOne")),
        ("tiny-calls", Some("addOne")),
        ("type-switch", Some("addOne")),
    ] {
        let source = fs::read_to_string(root.join(format!("{name}.js"))).unwrap();
        let module = compile_verified(&source);
        let limits = JitConfig::default().limits();
        let report = analyze_module_eligibility(&module, limits);
        assert_eq!(report.eligible_fns, usize::from(leaf.is_some()), "{name}");
        if let Some(leaf) = leaf {
            let mir = negu_jit_mir::lower_function(&module, find_fn_idx(&module, leaf), limits);
            mir.validate().unwrap();
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[test]
fn arm64_republication_observes_new_code_and_respects_aapcs64() {
    let images = [
        compile_verified("function f(x){return x+1;}"),
        compile_verified("function f(x){return x-1;}"),
    ];
    let mut jit = JitEngine::new(JitConfig {
        enabled: true,
        max_compiled_functions: 1,
        ..Default::default()
    });
    for round in 0..128 {
        let index = round % 2;
        let (id, exit, _, _, left) = run_jit_call(
            &mut jit,
            &images[index],
            1,
            &[Value::from_int32(41)],
            100,
            None,
            None,
        );
        assert_eq!(
            jit.compiled_backend(id),
            Some(JitBackendKind::BaselineAarch64)
        );
        assert!(
            jit.pc_map(id)
                .unwrap()
                .iter()
                .all(|e| e.native_offset % 4 == 0)
        );
        assert!(matches!(exit,JitOutcome::Return(v) if v.as_number()==Some([42.,40.][index])));
        assert!(left < 100);
        jit.retire_all();
        assert_eq!(jit.stats().code_bytes_used, 0);
    }
    assert_eq!(jit.stats().native_entries, 128);
    assert_eq!(jit.stats().deopt_exits, 0);
}

#[test]
fn multi_function_promotion_respects_budgets_deopt_gc_and_retirement() {
    use negu_engine::deopt::{LeafExit, call_with_leaf};

    let src = r#"
function addOne(x) {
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
"#;
    let budget = 500_000usize;
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(budget)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let nbc = engine.compile_to_nbc(src).unwrap();
    let module = engine.load_nbc(&nbc).unwrap();
    let prog = engine.install_module(&mut ctx, module.clone()).unwrap();
    engine.invoke(&mut ctx, prog).unwrap();

    let f_add = ctx.get_global("addOne").unwrap();
    let f_sum = ctx.get_global("sumLoop").unwrap();
    let idx_add = find_fn_idx(&module, "addOne");
    let idx_sum = find_fn_idx(&module, "sumLoop");

    let cfg = JitConfig {
        enabled: true,
        ..Default::default()
    };
    assert_eq!(cfg.max_compiled_functions, 256);
    assert_eq!(cfg.max_code_bytes, 2 * 1024 * 1024);
    assert_eq!(cfg.max_metadata_bytes, 4 * 1024 * 1024);

    let mut jit = JitEngine::new(cfg);
    let id_add = jit.compile_function(&module, idx_add).unwrap();
    let code_after_first = jit.stats().code_bytes_used;
    let meta_after_first = jit.stats().metadata_bytes_used;
    assert!(code_after_first > 0 && meta_after_first > 0);

    let id_sum = jit.compile_function(&module, idx_sum).unwrap();
    assert_eq!(jit.stats().compiled_fns, 2);
    assert!(jit.stats().code_bytes_used > code_after_first);
    assert!(jit.stats().metadata_bytes_used > meta_after_first);
    assert!(jit.stats().code_bytes_used <= cfg.max_code_bytes);
    assert!(jit.stats().metadata_bytes_used <= cfg.max_metadata_bytes);

    let enter_with =
        |jit: &mut JitEngine, leaf: &mut negu_engine::deopt::LeafState<'_>, target_idx: u32, id| {
            assert_eq!(leaf.function, target_idx);
            match jit
                .execute(
                    id,
                    leaf.regs,
                    &mut leaf.acc,
                    &mut leaf.budget,
                    Some(leaf.interrupt),
                )
                .unwrap()
            {
                JitOutcome::Return(_) => LeafExit::Return,
                JitOutcome::Interrupt { .. } => LeafExit::Interrupt,
                JitOutcome::Deopt { pc } => LeafExit::Resume(pc),
            }
        };

    // Llamadas repetidas alternadas con GC forzado entre ellas.
    for round in 0..8 {
        let r_add = call_with_leaf(
            &mut ctx,
            f_add,
            Value::UNDEFINED,
            &[Value::from_int32(round)],
            budget,
            |leaf| enter_with(&mut jit, leaf, idx_add, id_add),
        )
        .unwrap();
        assert_eq!(r_add.as_number(), Some((round + 1) as f64));
        ctx.collect_garbage();

        let r_sum = call_with_leaf(
            &mut ctx,
            f_sum,
            Value::UNDEFINED,
            &[Value::from_int32(25)],
            budget,
            |leaf| enter_with(&mut jit, leaf, idx_sum, id_sum),
        )
        .unwrap();
        assert_eq!(r_sum.as_number(), Some(300.0));
        ctx.collect_garbage();
    }
    assert_eq!(jit.stats().native_entries, 16);
    assert_eq!(jit.stats().deopt_exits, 0);

    // Desoptimización en addOne("4") -> "41" con presupuesto exacto sin corromper sumLoop.
    let s4 = ctx.alloc_string_utf8("4").unwrap();
    ctx.set_global("s4", s4).unwrap();
    let ref_add = engine
        .call_function(&mut ctx, f_add, Value::UNDEFINED, &[s4])
        .unwrap();
    let expected_add = ctx.format_value(ref_add);
    let exact_cost = budget - ctx.last_budget_left;
    let actual_add = call_with_leaf(
        &mut ctx,
        f_add,
        Value::UNDEFINED,
        &[s4],
        exact_cost,
        |leaf| enter_with(&mut jit, leaf, idx_add, id_add),
    )
    .unwrap();
    assert_eq!(ctx.format_value(actual_add), expected_add);
    assert_eq!(expected_add, "41");
    assert_eq!(ctx.last_budget_left, 0);
    assert_eq!(jit.stats().deopt_exits, 1);

    let still_ok = call_with_leaf(
        &mut ctx,
        f_sum,
        Value::UNDEFINED,
        &[Value::from_int32(10)],
        budget,
        |leaf| enter_with(&mut jit, leaf, idx_sum, id_sum),
    )
    .unwrap();
    assert_eq!(still_ok.as_number(), Some(45.0));
    assert_eq!(jit.stats().deopt_exits, 1);

    // Agotamiento de presupuesto e interrupción cooperativa.
    let oob = call_with_leaf(
        &mut ctx,
        f_sum,
        Value::UNDEFINED,
        &[Value::from_int32(50)],
        2,
        |leaf| enter_with(&mut jit, leaf, idx_sum, id_sum),
    );
    assert!(matches!(oob, Err(negu_engine::VmError::BudgetExceeded)));

    ctx.interrupt_handle().request_interrupt();
    let intr = call_with_leaf(
        &mut ctx,
        f_sum,
        Value::UNDEFINED,
        &[Value::from_int32(50)],
        budget,
        |leaf| enter_with(&mut jit, leaf, idx_sum, id_sum),
    );
    assert!(matches!(intr, Err(negu_engine::VmError::Interrupted)));

    // Retirada conjunta devuelve ambos contadores a 0 e invalida los IDs previos.
    jit.retire_all();
    assert_eq!(jit.stats().compiled_fns, 0);
    assert_eq!(jit.stats().code_bytes_used, 0);
    assert_eq!(jit.stats().metadata_bytes_used, 0);
    for stale in [id_add, id_sum] {
        assert!(matches!(
            jit.execute(stale, &mut [0; 64], &mut 0, &mut 50, None),
            Err(JitError::InvalidFunctionId)
        ));
    }
}
