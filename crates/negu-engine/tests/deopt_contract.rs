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
