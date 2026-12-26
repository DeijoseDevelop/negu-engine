#![cfg(feature = "full")]

use negu_engine::{Engine, Error, ExecutionTier};
use std::{cell::RefCell, ops::ControlFlow, rc::Rc};

#[test]
fn debug_hook_sees_nested_frames_and_can_interrupt_before_dispatch() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder().execution_tier(tier).build();
        let mut ctx = engine.create_context().unwrap();
        let events = Rc::new(RefCell::new(Vec::new()));
        let trace = events.clone();
        ctx.set_debug_hook(move |frame| {
            trace
                .borrow_mut()
                .push((frame.function, frame.pc, frame.location()));
            if frame.depth > 1 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        });
        let source = "function f(a) {\n return a+1;\n}\nf(41);";
        assert!(matches!(
            engine.eval_in(&mut ctx, source),
            Err(Error::Interrupted)
        ));
        assert!(events.borrow().iter().any(|e| e.2.is_some()));
        assert_eq!(events.borrow().last().unwrap().1, 0);
        ctx.clear_debug_hook();
        assert_eq!(
            engine.eval_in(&mut ctx, source).unwrap().as_int32(),
            Some(42)
        );
    }
}

#[test]
fn stripped_module_reports_no_location() {
    let engine = Engine::new(1000);
    let mut ctx = engine.create_context().unwrap();
    ctx.set_debug_hook(|frame| {
        assert_eq!(frame.location(), None);
        ControlFlow::Continue(())
    });
    let module = engine
        .load_nbc(&engine.compile_to_nbc_compact("42;").unwrap())
        .unwrap();
    assert_eq!(
        engine.run_module(&mut ctx, module).unwrap().as_int32(),
        Some(42)
    );
}
