//! Inyección de salidas antes de cada operación segura del piloto.
use crate::{JitConfig, JitEngine, JitOutcome, baseline_x64};
use negu_engine::{Engine, ExecutionTier, VmError, deopt::*};

#[test]
fn collect_and_cancel_at_each_native_safepoint() {
    let src = "function sum(n){let s=0; while(n>0){s=s+n; n=n-1;} return s;}
        let trace=['enter']; let obj={value:21}; let result=sum(6);
        trace.push(result===obj.value?'ok':'bad'); trace.join('|');";
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T0)
        .instruction_budget(10000)
        .build();
    let module = engine
        .load_nbc(&engine.compile_to_nbc(src).unwrap())
        .unwrap();
    let mut reference = engine.create_context().unwrap();
    // Un RET implícito tras un retorno explícito puede ser inalcanzable.
    // El recorrido independiente de T0 determina los PC exigibles.
    let visited = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeSet::new()));
    let trace = visited.clone();
    reference.set_debug_hook(move |f| {
        if f.function == 1 {
            trace.borrow_mut().insert(f.pc as u32);
        }
        std::ops::ControlFlow::Continue(())
    });
    let value = engine.run_module(&mut reference, module.clone()).unwrap();
    assert_eq!(reference.format_value(value), "enter|ok");
    let point = *StackMap::build(&module)
        .unwrap()
        .entries()
        .iter()
        .find(|p| p.function == 1 && p.pc == 0)
        .unwrap();
    let mut jit = JitEngine::new(JitConfig {
        enabled: true,
        ..Default::default()
    });
    let mir = jit.prepare_fn(&module, point.function).unwrap();
    let normal = baseline_x64::compile_baseline_x64(&mir).unwrap();
    let stops: Vec<_> = normal
        .safepoints
        .iter()
        .filter(|s| visited.borrow().contains(&s.bc_pc))
        .collect();
    assert!(stops.len() >= 4);
    for stop in &stops {
        let buf = baseline_x64::emit_function(&mir, Some(stop.bc_pc)).unwrap();
        let id = jit.publish_buffer(buf, mir.frame_size as usize, 0).unwrap();
        for cancel in [false, true] {
            let mut ctx = engine.create_context().unwrap();
            let interrupt = ctx.interrupt_handle();
            let module_id = ctx.load_module(module.clone()).unwrap();
            let mut state = capture_deopt_at(&mut ctx, module_id, point, 10000).unwrap();
            state
                .run_leaf(|leaf| {
                    let out = jit
                        .execute(
                            id,
                            leaf.regs,
                            &mut leaf.acc,
                            &mut leaf.budget,
                            Some(leaf.interrupt),
                        )
                        .unwrap();
                    let JitOutcome::Deopt { pc } = out else {
                        panic!("punto no alcanzado: {stop:?}")
                    };
                    assert_eq!(pc, stop.bc_pc);
                    LeafExit::Resume(pc)
                })
                .unwrap();
            state.collect();
            if cancel {
                interrupt.request_interrupt();
                assert!(matches!(
                    execute_from_deopt(state),
                    Err(VmError::Interrupted)
                ));
            } else {
                let (value, left) = execute_from_deopt(state).unwrap();
                assert_eq!(ctx.format_value(value), "enter|ok");
                assert_eq!(left, reference.last_budget_left, "{stop:?}");
            }
        }
        jit.retire_all();
    }
    assert_eq!(jit.stats().native_entries, 2 * stops.len() as u64);
    eprintln!(
        "puntos seguros comprobados: {}/{}",
        stops.len(),
        normal.safepoints.len()
    );
}
