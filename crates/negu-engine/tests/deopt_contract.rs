#![cfg(feature = "full")]
use negu_engine::{Engine, ExecutionTier, deopt::*};
use std::{cell::RefCell, ops::ControlFlow, rc::Rc};

#[test]
fn resume_with_live_roots_and_exact_budget() {
    for src in [
        "let s=0;for(let i=0;i<5;i++)s+=i;s;",
        "function f(n){if(n<=1)return 1;return n*f(n-1);}f(4);",
        "function make(x){return ()=>x.n;} let f=make({n:42});f();",
        "let n=0;try{throw {n:5}}catch(e){n=e.n}finally{n+=1} n;",
        "function f(){try{throw {n:8}}finally{let x=1;}}let r;try{f()}catch(e){r=e.n}r;",
    ] {
        let e = Engine::builder()
            .execution_tier(ExecutionTier::T0)
            .instruction_budget(10000)
            .build();
        let module = e.load_nbc(&e.compile_to_nbc(src).unwrap()).unwrap();
        let map = StackMap::build(&module).unwrap();
        map.verify(&module).unwrap();
        let visited = Rc::new(RefCell::new(Vec::new()));
        let log = visited.clone();
        let mut ctx = e.create_context().unwrap();
        ctx.set_debug_hook(move |f| {
            log.borrow_mut().push((f.function, f.pc));
            ControlFlow::Continue(())
        });
        let expected = e.run_module(&mut ctx, module.clone()).unwrap();
        let remaining = ctx.last_budget_left;
        for &point in map
            .entries()
            .iter()
            .filter(|p| visited.borrow().contains(&(p.function, p.pc as usize)))
        {
            let mut other = e.create_context().unwrap();
            let id = other.load_module(module.clone()).unwrap();
            let mut state = capture_deopt_at(&mut other, id, point, 10000).unwrap();
            assert_eq!(state.frames().last().unwrap().pc, point.pc as usize);
            state.collect();
            let (value, budget) = execute_from_deopt(state).unwrap();
            assert_eq!(
                (value.raw_bits(), budget),
                (expected.raw_bits(), remaining),
                "{src} {point:?}"
            );
        }
    }
}

#[test]
fn publishing_requires_cache_sync_and_quiescence() {
    use WxPolicy::*;
    assert!(!Writable.permits(Executable, true, false));
    assert!(Writable.permits(Executable, true, true));
    assert!(!Executable.permits(Writable, false, true));
    assert!(Executable.permits(Writable, true, false));
}

#[test]
fn invalid_slot_count_and_interrupt_prevent_resume() {
    use negu_engine::VmError;
    let e = Engine::builder().execution_tier(ExecutionTier::T0).build();
    let module = e.load_nbc(&e.compile_to_nbc("1;").unwrap()).unwrap();
    let point = StackMap::build(&module).unwrap().entries()[0];
    let mut ctx = e.create_context().unwrap();
    let id = ctx.load_module(module).unwrap();
    let mut bad = point;
    bad.slots += 1;
    assert!(matches!(
        capture_deopt_at(&mut ctx, id, bad, 1000),
        Err(VmError::InvalidBytecode)
    ));
    let interrupt = ctx.interrupt_handle();
    let state = capture_deopt_at(&mut ctx, id, point, 1000).unwrap();
    interrupt.request_interrupt();
    assert!(matches!(
        execute_from_deopt(state),
        Err(VmError::Interrupted)
    ));
}

#[test]
fn pilot_numeric_coercion_and_single_effect_resume_t0_and_t1() {
    use negu_engine::{DebugStepMode, RunOutcome};

    let src = "\
let effects = 0;\n\
function addOne(x) {\n\
  effects++;\n\
  return x + 1;\n\
}\n\
let out = '' + addOne(1) + '|' + addOne(2) + '|' + addOne('4') + '|' + effects;\n\
out;\n";

    // 1. T0 capture_deopt_at / execute_from_deopt con GC en cada safepoint visitado de addOne.
    let e0 = Engine::builder()
        .execution_tier(ExecutionTier::T0)
        .instruction_budget(50_000)
        .build();
    let module = e0.load_nbc(&e0.compile_to_nbc(src).unwrap()).unwrap();
    let map = StackMap::build(&module).unwrap();
    let visited = Rc::new(RefCell::new(Vec::new()));
    let log = visited.clone();
    let mut ref_ctx = e0.create_context().unwrap();
    ref_ctx.set_debug_hook(move |f| {
        if f.function == 1 {
            log.borrow_mut().push((f.function, f.pc));
        }
        ControlFlow::Continue(())
    });
    let expected = e0.run_module(&mut ref_ctx, module.clone()).unwrap();
    let expected_str = ref_ctx.format_value(expected);
    let expected_budget = ref_ctx.last_budget_left;
    assert_eq!(expected_str, "2|3|41|3");

    let mut tested_points = 0usize;
    for &point in map
        .entries()
        .iter()
        .filter(|p| p.function == 1 && visited.borrow().contains(&(p.function, p.pc as usize)))
    {
        let mut other = e0.create_context().unwrap();
        let id = other.load_module(module.clone()).unwrap();
        let mut state = capture_deopt_at(&mut other, id, point, 50_000).unwrap();
        state.collect();
        let (value, budget) = execute_from_deopt(state).unwrap();
        assert_eq!(other.format_value(value), "2|3|41|3", "{point:?}");
        assert_eq!(budget, expected_budget, "{point:?}");
        tested_points += 1;
    }
    assert!(tested_points > 0);

    // 2. PausedSession en T0 y T1 para el caso de aceptación y bordes numéricos.
    let edges_src = "\
'' + Number.isNaN(0 / 0) + '|' + Object.is(-0, 0 * -1) + '|' + (1 / 0) + '|' + (2147483647 + 1);\n";
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .execution_tier(tier)
            .instruction_budget(50_000)
            .build();
        for (case_src, expect_text) in [
            (src, "2|3|41|3"),
            (edges_src, "true|true|Infinity|2147483648"),
        ] {
            let (bytes, locals) = engine.compile_to_nbc_with_locals(case_src).unwrap();
            let mod_v = engine.load_nbc(&bytes).unwrap();
            let mut ref_c = engine.create_context().unwrap();
            let ref_val = engine.run_module(&mut ref_c, mod_v.clone()).unwrap();
            assert_eq!(ref_c.format_value(ref_val), expect_text, "{tier:?}");
            let ref_budget = ref_c.last_budget_left;

            let bp = StackMap::build(&mod_v)
                .unwrap()
                .entries()
                .iter()
                .find(|e| {
                    if case_src == src {
                        e.function == 1 && e.pc > 0
                    } else {
                        e.pc > 0
                    }
                })
                .copied()
                .unwrap();

            let mut dbg_c = engine.create_context().unwrap();
            let mod_id = engine
                .load_module_with_debug(&mut dbg_c, mod_v, None, Some(locals))
                .unwrap();
            let mut session = match engine
                .debug_start_loaded(
                    &mut dbg_c,
                    mod_id,
                    &[(mod_id, bp.function, bp.pc as usize)],
                    DebugStepMode::Continue,
                )
                .unwrap()
            {
                RunOutcome::Paused(s) => s,
                RunOutcome::Completed(_) => panic!("se esperaba pausa ({tier:?})"),
            };
            let _ = session.collect_garbage();
            let stepped = session.step_into().unwrap();
            let final_val = match stepped {
                RunOutcome::Paused(mut s2) => {
                    let _ = s2.collect_garbage();
                    match s2.continue_run().unwrap() {
                        RunOutcome::Completed(v) => v,
                        RunOutcome::Paused(s3) => {
                            let mut cur = RunOutcome::Paused(s3);
                            loop {
                                match cur {
                                    RunOutcome::Completed(v) => break v,
                                    RunOutcome::Paused(mut sn) => {
                                        let _ = sn.collect_garbage();
                                        cur = sn.continue_run().unwrap();
                                    }
                                }
                            }
                        }
                    }
                }
                RunOutcome::Completed(v) => v,
            };
            assert_eq!(dbg_c.format_value(final_val), expect_text, "{tier:?}");
            assert_eq!(dbg_c.last_budget_left, ref_budget, "{tier:?}");
        }
    }
}

#[test]
fn pilot_recursive_and_interrupt_contract_t0_and_t1() {
    use negu_engine::{DebugStepMode, RunOutcome, VmError};

    let src = "function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); } fib(8);";
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .execution_tier(tier)
            .instruction_budget(200_000)
            .build();
        let (bytes, locals) = engine.compile_to_nbc_with_locals(src).unwrap();
        let module = engine.load_nbc(&bytes).unwrap();
        let mut ref_ctx = engine.create_context().unwrap();
        let expected = engine.run_module(&mut ref_ctx, module.clone()).unwrap();
        assert_eq!(expected.as_number(), Some(21.0));
        let expected_budget = ref_ctx.last_budget_left;

        let bp = StackMap::build(&module)
            .unwrap()
            .entries()
            .iter()
            .find(|e| e.function == 1 && e.pc > 0)
            .copied()
            .unwrap();

        let mut ctx = engine.create_context().unwrap();
        let mod_id = engine
            .load_module_with_debug(&mut ctx, module.clone(), None, Some(locals.clone()))
            .unwrap();
        let mut session = match engine
            .debug_start_loaded(
                &mut ctx,
                mod_id,
                &[(mod_id, bp.function, bp.pc as usize)],
                DebugStepMode::Continue,
            )
            .unwrap()
        {
            RunOutcome::Paused(s) => s,
            RunOutcome::Completed(_) => panic!("se esperaba pausa en fib ({tier:?})"),
        };
        let _ = session.collect_garbage();
        // Al continuar sin breakpoints nuevos (solo quitando hit repetido vía continue), completar.
        let mut cur = session.continue_run().unwrap();
        let final_val = loop {
            match cur {
                RunOutcome::Completed(v) => break v,
                RunOutcome::Paused(mut s) => {
                    let _ = s.collect_garbage();
                    cur = s.continue_run().unwrap();
                }
            }
        };
        assert_eq!(final_val.as_number(), Some(21.0), "{tier:?}");
        assert_eq!(ctx.last_budget_left, expected_budget, "{tier:?}");

        // Interrupción solicitada durante la pausa no debe poder capturarse en JS.
        let mut int_ctx = engine.create_context().unwrap();
        let ih = int_ctx.interrupt_handle();
        let mod_id2 = engine
            .load_module_with_debug(&mut int_ctx, module, None, Some(locals))
            .unwrap();
        let session2 = match engine
            .debug_start_loaded(
                &mut int_ctx,
                mod_id2,
                &[(mod_id2, bp.function, bp.pc as usize)],
                DebugStepMode::Continue,
            )
            .unwrap()
        {
            RunOutcome::Paused(s) => s,
            RunOutcome::Completed(_) => panic!("se esperaba pausa antes de interrumpir ({tier:?})"),
        };
        ih.request_interrupt();
        assert!(matches!(session2.continue_run(), Err(VmError::Interrupted)));
    }
}
