#![cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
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
                assert!(leaf.budget < before);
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
