#![cfg(all(
    any(target_os = "linux", all(target_os = "windows", target_env = "msvc")),
    any(
        target_arch = "x86_64",
        all(target_arch = "aarch64", target_endian = "little")
    ),
    target_pointer_width = "64"
))]
use negu_engine::{Engine, ExecutionTier, VmError, deopt::*};
use negu_jit::{JitConfig, JitEngine, JitOutcome};

fn enter(state: &mut DeoptState<'_>, jit: &mut JitEngine) -> Result<(), VmError> {
    state.run_leaf(|leaf| {
        let Ok(id) = jit.compile_function(leaf.module, leaf.function) else {
            return LeafExit::Fallback;
        };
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
    })
}

#[test]
fn native_leaf_to_interpreter_once_with_gc_and_finally() {
    for (arg, expected, guard) in [
        ("4", "5", false),
        ("'4'", "'41'", true),
        ("2147483647", "2147483648", true),
        ("null", "1", true),
        ("true", "2", true),
        ("-1/0", "-1/0", true),
        ("0/0", "0/0", true),
        ("1/0", "1/0", true),
        ("-0", "1", true),
    ] {
        let src = format!(
            "let effects=0; function inc(x){{let y=x; return y+1;}} let result; try {{effects++; result=inc({arg});}} finally {{effects++;}} effects===2 && Object.is(result,{expected});"
        );
        let engine = Engine::builder()
            .execution_tier(ExecutionTier::T0)
            .instruction_budget(10000)
            .build();
        let module = engine
            .load_nbc(&engine.compile_to_nbc(&src).unwrap())
            .unwrap();
        let mut reference = engine.create_context().unwrap();
        let expected_value = engine.run_module(&mut reference, module.clone()).unwrap();
        assert_eq!(
            expected_value.raw_bits(),
            negu_engine::Value::TRUE.raw_bits(),
            "{arg}"
        );
        let t1 = Engine::builder()
            .execution_tier(ExecutionTier::T1)
            .instruction_budget(10000)
            .build();
        let mut other = t1.create_context().unwrap();
        assert_eq!(
            t1.run_module(&mut other, module.clone())
                .unwrap()
                .raw_bits(),
            expected_value.raw_bits()
        );
        assert_eq!(other.last_budget_left, reference.last_budget_left);
        let point = *StackMap::build(&module)
            .unwrap()
            .entries()
            .iter()
            .find(|p| p.function == 1 && p.pc == 0)
            .unwrap();
        let mut ctx = engine.create_context().unwrap();
        let id = ctx.load_module(module).unwrap();
        let mut state = capture_deopt_at(&mut ctx, id, point, 10000).unwrap();
        let mut jit = JitEngine::new(JitConfig {
            enabled: true,
            ..Default::default()
        });
        state.collect();
        enter(&mut state, &mut jit).unwrap();
        jit.require_native_entry().unwrap();
        assert_eq!(jit.stats().deopt_exits, u64::from(guard), "{arg}");
        if guard {
            assert!(state.frames().last().unwrap().pc > 0);
        }
        state.collect();
        let (result, budget) = execute_from_deopt(state).unwrap();
        assert_eq!(
            result.raw_bits(),
            negu_engine::Value::TRUE.raw_bits(),
            "{arg}"
        );
        assert_eq!(budget, reference.last_budget_left, "{arg}");
    }
}

fn with_leaf(src: &str, check: impl FnOnce(DeoptState<'_>, negu_engine::InterruptHandle)) {
    let engine = Engine::builder().execution_tier(ExecutionTier::T0).build();
    let module = engine
        .load_nbc(&engine.compile_to_nbc(src).unwrap())
        .unwrap();
    let point = *StackMap::build(&module)
        .unwrap()
        .entries()
        .iter()
        .find(|p| p.function == 1 && p.pc == 0)
        .unwrap();
    let mut ctx = engine.create_context().unwrap();
    let interrupt = ctx.interrupt_handle();
    let id = ctx.load_module(module).unwrap();
    check(
        capture_deopt_at(&mut ctx, id, point, 10000).unwrap(),
        interrupt,
    );
}

#[test]
fn invalid_resume_is_atomic_and_interrupt_is_not_catchable() {
    with_leaf(
        "function f(x){return x+1;} try{f(3);}catch(e){7;}",
        |mut state, interrupt| {
            let before = state.budget_left();
            for exit in [LeafExit::Resume(u32::MAX), LeafExit::Return] {
                assert!(matches!(
                    state.run_leaf(|leaf| {
                        leaf.acc = 0;
                        exit
                    }),
                    Err(VmError::InvalidBytecode)
                ));
                assert_eq!(state.budget_left(), before);
                assert_eq!(state.frames().last().unwrap().pc, 0);
            }
            assert!(matches!(
                state.run_leaf(|leaf| {
                    leaf.budget += 1;
                    LeafExit::Resume(0)
                }),
                Err(VmError::InvalidBytecode)
            ));
            interrupt.request_interrupt();
            assert!(matches!(
                state.run_leaf(|_| panic!("entrada tras interrupción")),
                Err(VmError::Interrupted)
            ));
            assert!(matches!(
                execute_from_deopt(state),
                Err(VmError::Interrupted)
            ));
        },
    );
}

#[test]
fn coercion_throw_reaches_interpreted_handlers() {
    for caught in [true, false] {
        let call = if caught {
            "let n=0;try{f(x);}catch(e){n=e;}finally{n++;} n;"
        } else {
            "f(x);"
        };
        let src = format!(
            "function f(x){{return x+1;}} let x={{valueOf:function(){{throw 41;}}}};{call}"
        );
        with_leaf(&src, |mut state, _| {
            let mut jit = JitEngine::new(JitConfig {
                enabled: true,
                ..Default::default()
            });
            enter(&mut state, &mut jit).unwrap();
            assert_eq!(jit.stats().deopt_exits, 1);
            state.collect();
            let result = execute_from_deopt(state);
            if caught {
                assert_eq!(result.unwrap().0.as_number(), Some(42.0));
            } else {
                assert!(matches!(result, Err(VmError::UncaughtException { .. })));
            }
        });
    }
}

#[test]
fn caller_oom_after_native_return_cannot_be_caught() {
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T0)
        .heap_limit(512 * 1024)
        .instruction_budget(2_000_000)
        .build();
    let src = "function f(x){return x+1;} var a=[]; try {var n=f(1); while(true){a.push({x:n,y:2});}} catch(e){42;}";
    let module = engine
        .load_nbc(&engine.compile_to_nbc(src).unwrap())
        .unwrap();
    let point = *StackMap::build(&module)
        .unwrap()
        .entries()
        .iter()
        .find(|p| p.function == 1 && p.pc == 0)
        .unwrap();
    let mut ctx = engine.create_context().unwrap();
    let id = ctx.load_module(module).unwrap();
    let mut state = capture_deopt_at(&mut ctx, id, point, 2_000_000).unwrap();
    let mut jit = JitEngine::new(JitConfig {
        enabled: true,
        ..Default::default()
    });
    enter(&mut state, &mut jit).unwrap();
    jit.require_native_entry().unwrap();
    assert_eq!(jit.stats().deopt_exits, 0);
    assert!(matches!(
        execute_from_deopt(state),
        Err(VmError::OutOfMemory)
    ));
}

#[test]
fn cancellation_at_native_back_edge_bypasses_catch() {
    with_leaf(
        "function f(x){while(x>0){x=x-1;} return x;} try{f(100);}catch(e){42;}",
        |mut state, interrupt| {
            let mut jit = JitEngine::new(JitConfig {
                enabled: true,
                ..Default::default()
            });
            let result = state.run_leaf(|leaf| {
                let id = jit.compile_function(leaf.module, leaf.function).unwrap();
                let before = leaf.budget;
                interrupt.request_interrupt();
                let outcome = jit
                    .execute(
                        id,
                        leaf.regs,
                        &mut leaf.acc,
                        &mut leaf.budget,
                        Some(leaf.interrupt),
                    )
                    .unwrap();
                assert!(matches!(outcome, JitOutcome::Interrupt { .. }));
                let charged = before - leaf.budget;
                // Antes del primer retroceso cada PC se visita como máximo una vez.
                assert!((1..=jit.pc_map(id).unwrap().len() as u64).contains(&charged));
                eprintln!("instrucciones hasta cancelar: {charged}");
                LeafExit::Interrupt
            });
            assert!(matches!(result, Err(VmError::Interrupted)));
            assert_eq!(jit.stats().interrupt_exits, 1);
            assert!(matches!(
                execute_from_deopt(state),
                Err(VmError::Interrupted)
            ));
        },
    );
}

/// Ejecutar tras compilar negu-aot y su runtime en release. El binario AOT
/// recibe exactamente los bytes verificados por las tres rutas de la VM.
#[test]
#[ignore = "requiere el workspace AOT en release y clang"]
fn differential_same_image_and_budget() {
    use std::{
        fs,
        path::Path,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let aot = root.join("backends/negu-aot/target/release");
    let suffix = std::env::consts::EXE_SUFFIX;
    let runtime = if cfg!(target_env = "msvc") {
        "negu_aot_rt.lib"
    } else {
        "libnegu_aot_rt.a"
    };
    let dir = root.join("benchmarks/results").join(format!(
        "o5-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let mut report = String::from("case\tbackend\tbudget\ttrace\n");
    for (i, arg) in [
        "4",
        "'4'",
        "2147483647",
        "null",
        "true",
        "-1/0",
        "0/0",
        "1/0",
        "-0",
        "loop",
        "mixed",
    ]
    .iter()
    .enumerate()
    {
        let src=match *arg {
            "loop"=>"function inc(x){while(x>0){x=x-1;} return x;} let t='A'; let v=inc(9); t+='B'; t+'|'+v;".to_owned(),
            "mixed"=>"function inc(x){return x+1;} let t='A'; let v=inc(3); t+=v; v=inc('4'); t+='B'; t+'|'+v;".to_owned(),
            _=>format!(
            "function inc(x){{let y=x; return y+1;}} let t='A'; let v=inc({arg}); t+='B'; t+'|'+typeof v+'|'+v+'|'+(1/({arg}));"
        ),
        };
        let engine = Engine::builder()
            .execution_tier(ExecutionTier::T0)
            .instruction_budget(10000)
            .build();
        let bytes = engine.compile_to_nbc(&src).unwrap();
        let module = engine.load_nbc(&bytes).unwrap();
        let mut ctx = engine.create_context().unwrap();
        let result = engine.run_module(&mut ctx, module.clone()).unwrap();
        let expected = ctx.format_value(result);
        let left = ctx.last_budget_left;
        let cost = 10000 - left;
        let t1 = Engine::builder()
            .execution_tier(ExecutionTier::T1)
            .instruction_budget(10000)
            .build();
        let mut other = t1.create_context().unwrap();
        let result = t1.run_module(&mut other, module.clone()).unwrap();
        assert_eq!(
            (other.format_value(result), other.last_budget_left),
            (expected.clone(), left)
        );
        let point = *StackMap::build(&module)
            .unwrap()
            .entries()
            .iter()
            .find(|p| p.function == 1 && p.pc == 0)
            .unwrap();
        let mut ctx = engine.create_context().unwrap();
        let id = ctx.load_module(module).unwrap();
        let mut state = capture_deopt_at(&mut ctx, id, point, 10000).unwrap();
        let mut jit = JitEngine::new(JitConfig {
            enabled: true,
            ..Default::default()
        });
        enter(&mut state, &mut jit).unwrap();
        jit.require_native_entry().unwrap();
        state.collect();
        let (result, remaining) = execute_from_deopt(state).unwrap();
        assert_eq!(
            (ctx.format_value(result), remaining),
            (expected.clone(), left)
        );
        let image = dir.join(format!("{i}.nbc"));
        fs::write(&image, bytes).unwrap();
        for backend in ["llvm", "cranelift"] {
            let bin = dir.join(format!("{i}-{backend}{suffix}"));
            let json = bin.with_extension("json");
            let status = Command::new(aot.join(format!("negu-aot{suffix}")))
                .arg("build")
                .arg(&image)
                .arg("-o")
                .arg(&bin)
                .args(["--backend", backend, "--opt", "2", "--rt-lib"])
                .arg(aot.join(runtime))
                .arg("--report-json")
                .arg(&json)
                .status()
                .unwrap();
            assert!(status.success());
            let eligibility = fs::read_to_string(json).unwrap();
            assert!(
                eligibility
                    .lines()
                    .any(|l| l.contains("\"fn_idx\":1,") && l.contains("\"eligible\":true")),
                "{eligibility}"
            );
            let run = |budget: usize| {
                Command::new(&bin)
                    .arg("--budget")
                    .arg(budget.to_string())
                    .output()
                    .unwrap()
            };
            let exact = run(cost);
            assert!(
                exact.status.success(),
                "{arg} {backend} {cost}: {}",
                String::from_utf8_lossy(&exact.stderr)
            );
            assert_eq!(
                String::from_utf8(exact.stdout).unwrap().trim_end(),
                expected
            );
            let short = run(cost - 1);
            assert!(
                !short.status.success()
                    && String::from_utf8_lossy(&short.stderr)
                        .contains("presupuesto de instrucciones agotado"),
                "{arg} {backend} {cost}: {short:?}"
            );
            report.push_str(&format!("{arg}\t{backend}\t{cost}\t{expected}\n"));
            fs::remove_file(bin).unwrap();
        }
    }
    fs::write(dir.join("results.tsv"), report).unwrap();
    eprintln!("Evidencia en {}", dir.display());
}

#[test]
fn allocations_and_calls_keep_the_interpreted_frame() {
    for body in ["return {v:x}.v;", "return Math.abs(x);"] {
        let src = format!("function f(x){{{body}}} f(42);");
        with_leaf(&src, |mut state, _| {
            let mut jit = JitEngine::new(JitConfig {
                enabled: true,
                ..Default::default()
            });
            let before = state.budget_left();
            enter(&mut state, &mut jit).unwrap();
            assert_eq!(jit.stats().native_entries, 0);
            assert_eq!(jit.stats().ineligible_fns, 1);
            assert_eq!(state.budget_left(), before);
            state.collect();
            assert_eq!(execute_from_deopt(state).unwrap().0.as_number(), Some(42.0));
        });
    }
}

#[test]
fn js_calls_preserve_quota_across_retirement_and_overflow() {
    use std::{cell::RefCell, rc::Rc, sync::Arc};
    let src = "function inc(x){return x+1;} function twice(x){return x*2;}
        let o={twice:twice}; let sum=0; try {sum=inc(2147483647)+twice(7)+inc(4)+o.twice(8);}
        finally {sum++;} sum;";
    let engine = Engine::builder()
        .instruction_budget(10000)
        .execution_tier(ExecutionTier::T1)
        .build();
    let module = engine
        .load_nbc(&engine.compile_to_nbc(src).unwrap())
        .unwrap();
    let t0 = Engine::builder()
        .instruction_budget(10000)
        .execution_tier(ExecutionTier::T0)
        .build();
    let mut reference = t0.create_context().unwrap();
    let expected = t0.run_module(&mut reference, module.clone()).unwrap();
    assert_eq!(expected.as_number(), Some(2147483684.0));
    let mut ctx = engine.create_context().unwrap();
    let jit = Rc::new(RefCell::new(JitEngine::new(JitConfig {
        enabled: true,
        ..Default::default()
    })));
    let inc = jit.borrow_mut().compile_function(&module, 1).unwrap();
    let twice = jit.borrow_mut().compile_function(&module, 2).unwrap();
    let image = Arc::clone(&module);
    let backend = jit.clone();
    ctx.set_leaf_hook(Some(Box::new(move |leaf| {
        assert!(std::ptr::eq(leaf.module, image.as_ref()));
        let id = if leaf.function == 1 { inc } else { twice };
        let mut jit = backend.borrow_mut();
        match jit.execute(
            id,
            leaf.regs,
            &mut leaf.acc,
            &mut leaf.budget,
            Some(leaf.interrupt),
        ) {
            Ok(JitOutcome::Return(_)) => LeafExit::Return,
            Ok(JitOutcome::Deopt { pc }) => {
                assert_eq!(id, inc);
                jit.retire(inc).unwrap();
                LeafExit::Resume(pc)
            }
            Err(negu_jit::JitError::InvalidFunctionId) if id == inc => LeafExit::Fallback,
            other => panic!("{other:?}"),
        }
    })));
    let actual = engine.run_module(&mut ctx, module).unwrap();
    ctx.set_leaf_hook(None);
    assert_eq!(actual.raw_bits(), expected.raw_bits());
    assert_eq!(ctx.last_budget_left, reference.last_budget_left);
    assert_eq!(jit.borrow().stats().native_entries, 3);
    assert_eq!(jit.borrow().stats().deopt_exits, 1);
    assert_eq!(jit.borrow().stats().compiled_fns, 1);
}

#[test]
fn method_guard_resumes_before_throw_and_respects_debug_hooks() {
    use std::{cell::RefCell, rc::Rc};
    let engine = Engine::builder()
        .instruction_budget(10000)
        .execution_tier(ExecutionTier::T1)
        .build();
    let src = "function inc(x){return x+1;} var o={inc:inc}, n=0;
               try {o.inc({valueOf:function(){n++;throw 40;}});}
               catch(e){n+=e;} finally{n++;} n;";
    let image = engine
        .load_nbc(&engine.compile_to_nbc(src).unwrap())
        .unwrap();
    let mut reference = engine.create_context().unwrap();
    assert_eq!(
        engine
            .run_module(&mut reference, image.clone())
            .unwrap()
            .as_number(),
        Some(42.0)
    );
    for debug in [false, true] {
        let mut ctx = engine.create_context().unwrap();
        if debug {
            ctx.set_debug_hook(|_| std::ops::ControlFlow::Continue(()));
        }
        let jit = Rc::new(RefCell::new(JitEngine::new(JitConfig {
            enabled: true,
            ..Default::default()
        })));
        let inc = jit.borrow_mut().compile_function(&image, 1).unwrap();
        let backend = jit.clone();
        ctx.set_leaf_hook(Some(Box::new(move |leaf| {
            if leaf.function != 1 {
                return LeafExit::Fallback;
            }
            match backend
                .borrow_mut()
                .execute(
                    inc,
                    leaf.regs,
                    &mut leaf.acc,
                    &mut leaf.budget,
                    Some(leaf.interrupt),
                )
                .unwrap()
            {
                JitOutcome::Deopt { pc } => LeafExit::Resume(pc),
                other => panic!("{other:?}"),
            }
        })));
        let actual = engine.run_module(&mut ctx, image.clone()).unwrap();
        assert_eq!(actual.as_number(), Some(42.0));
        assert_eq!(ctx.last_budget_left, reference.last_budget_left);
        assert_eq!(jit.borrow().stats().deopt_exits, u64::from(!debug));
    }
}
