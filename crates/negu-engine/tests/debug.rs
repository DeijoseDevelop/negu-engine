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
#[test]
fn mapped_locals() {
    use negu_engine::SourceMap;
    let map = SourceMap::parse(
        r#"{"version":3,"sources":["a\u002ets"],"names":["f"],"mappings":"AAAAA,GAAC;AACA"}"#,
    )
    .unwrap();
    assert_eq!(map.lookup(1, 3).unwrap().name, Some("f"));
    assert_eq!(map.lookup(2, 1).unwrap().column, 2);
    for bad in ["g", "ABAA", "AA", "ACAA", "///////A", "AAAA,"] {
        assert!(
            SourceMap::parse(&format!(
                r#"{{"version":3,"sources":["a"],"mappings":"{bad}"}}"#
            ))
            .is_err()
        );
    }
    let e = Engine::new(10000);
    let src = "function f(a){let n=a+1; function g(){return n;} return g();} f(41);";
    assert_eq!(
        e.compile_to_nbc(src).unwrap(),
        e.compile_to_nbc_with_locals(src).unwrap().0
    );
    let mut ctx = e.create_context().unwrap();
    let seen = Rc::new(std::cell::Cell::new(false));
    let hit = seen.clone();
    ctx.set_debug_hook(move |f| {
        if f.local_by_name("n").and_then(|v| v.as_int32()) == Some(42)
            && f.local_by_name("a").and_then(|v| v.as_int32()) == Some(41)
        {
            assert_eq!(f.original_location().unwrap().source, "a.ts");
            hit.set(true);
        }
        ControlFlow::Continue(())
    });
    e.eval_in_with_debug(&mut ctx, src, Some(map)).unwrap();
    assert!(seen.get());
}

#[test]
fn shadowing_ends_with_the_block() {
    let e = Engine::new(10000);
    let mut ctx = e.create_context().unwrap();
    let values = Rc::new(RefCell::new(Vec::new()));
    let seen = values.clone();
    ctx.set_debug_hook(move |f| {
        let names = f.locals();
        assert!(names.iter().filter(|(n, _)| *n == "x").count() <= 1);
        if let Some(x) = f.local_by_name("x").and_then(|v| v.as_int32()) {
            assert_eq!(
                names.iter().find(|(n, _)| *n == "x").unwrap().1.as_int32(),
                Some(x)
            );
            seen.borrow_mut().push(x);
        }
        ControlFlow::Continue(())
    });
    e.eval_in_with_debug(
        &mut ctx,
        "function f(){let x=1;let y=x; {let x=2;y+=x;}return x+y;}f();",
        None,
    )
    .unwrap();
    values.borrow_mut().dedup();
    assert_eq!(&*values.borrow(), &[1, 2, 1]);
}
