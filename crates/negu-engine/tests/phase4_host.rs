#![cfg(feature = "compiler")]

//! Pruebas de integración de Fase 4 (`ADR-0016`): cola de jobs FIFO,
//! cancelación asíncrona no capturable, límite de módulos y reentrada GC-safe.

use std::cell::RefCell;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use negu_engine::{Engine, Error, Value};

#[test]
fn poll_jobs_runs_fifo_supports_reenqueue_gc_and_queue_limit() {
    let engine = Engine::builder()
        .instruction_budget(100_000)
        .max_jobs(3)
        .build();
    let mut ctx = engine.create_context().unwrap();

    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let log_c = Rc::clone(&log);
    Engine::register_native(
        &mut ctx,
        "record",
        1,
        Engine::make_host_callback(move |ctx, _this, args| {
            let msg = args
                .first()
                .map(|&v| ctx.format_value(v))
                .unwrap_or_default();
            log_c.borrow_mut().push(msg);
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();

    // Closure en cola que encola otro trabajo dinámicamente y usa una cadena en el heap.
    let f1 = engine
        .eval_in(&mut ctx, "(function(msg) { record('j1:' + msg); })")
        .unwrap();
    let f2 = engine
        .eval_in(&mut ctx, "(function(msg) { record('j2:' + msg); })")
        .unwrap();
    let s1 = ctx.alloc_string_utf8("uno").unwrap();
    let s2 = ctx.alloc_string_utf8("dos").unwrap();
    let s3 = ctx.alloc_string_utf8("tres").unwrap();

    Engine::enqueue_job(&mut ctx, f1, Value::UNDEFINED, vec![s1]).unwrap();
    Engine::enqueue_job(&mut ctx, f2, Value::UNDEFINED, vec![s2]).unwrap();
    Engine::enqueue_job(&mut ctx, f1, Value::UNDEFINED, vec![s3]).unwrap();
    assert_eq!(ctx.pending_jobs(), 3);
    assert_eq!(
        Engine::enqueue_job(&mut ctx, f1, Value::UNDEFINED, vec![]).err(),
        Some(Error::JobQueueFull)
    );

    // Forzamos GC antes de drenar: las closures y strings en la cola deben sobrevivir.
    let _ = ctx.collect_garbage();

    // Drenamos de a 1 y comprobamos orden FIFO estricto.
    assert_eq!(engine.poll_jobs(&mut ctx, 1).unwrap(), 1);
    assert_eq!(ctx.pending_jobs(), 2);
    assert_eq!(log.borrow().as_slice(), &["j1:uno"]);

    // Ahora que hay espacio, re-encolamos desde un job (vía host callback).
    let reenqueue = Rc::new(RefCell::new(Some(f2)));
    let reenqueue_c = Rc::clone(&reenqueue);
    Engine::register_native(
        &mut ctx,
        "spawn_later",
        0,
        Engine::make_host_callback(move |ctx, _this, _args| {
            if let Some(cb) = reenqueue_c.borrow_mut().take() {
                let tail = ctx.alloc_string_utf8("cola")?;
                ctx.enqueue_job(cb, Value::UNDEFINED, vec![tail])?;
            }
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    let spawner = engine
        .eval_in(&mut ctx, "(function() { spawn_later(); })")
        .unwrap();
    assert_eq!(engine.poll_jobs(&mut ctx, 1).unwrap(), 1);
    Engine::enqueue_job(&mut ctx, spawner, Value::UNDEFINED, vec![]).unwrap();

    let executed = engine.poll_jobs(&mut ctx, 10).unwrap();
    assert_eq!(executed, 3);
    assert_eq!(ctx.pending_jobs(), 0);
    assert_eq!(
        log.borrow().as_slice(),
        &["j1:uno", "j2:dos", "j1:tres", "j2:cola"]
    );
}

#[test]
fn interrupt_from_another_thread_breaks_try_catch_loop_and_recovers() {
    let engine = Engine::builder().instruction_budget(500_000_000).build();
    let mut ctx = engine.create_context().unwrap();
    let handle = ctx.interrupt_handle();

    let trigger = handle.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(15));
        trigger.request_interrupt();
    });

    let err = engine
        .eval_in(&mut ctx, "try { while (true) {} } catch (e) { 42; }")
        .err();
    t.join().unwrap();

    assert_eq!(err, Some(Error::Interrupted));
    assert!(handle.is_interrupted());

    // Mientras la bandera siga activa, las llamadas inmediatas fallan con Interrupted.
    assert_eq!(
        engine.eval_in(&mut ctx, "1 + 2;").err(),
        Some(Error::Interrupted)
    );

    handle.clear();
    assert_eq!(
        engine
            .eval_in(&mut ctx, "1 + 2;")
            .ok()
            .and_then(Value::as_number),
        Some(3.0)
    );
}

#[test]
fn module_limit_is_enforced_per_context() {
    let engine = Engine::builder().max_modules(2).build();
    let mut ctx = engine.create_context().unwrap();
    let nbc = engine.compile_to_nbc("1 + 1;").unwrap();
    let m = engine.load_nbc(&nbc).unwrap();

    assert_eq!(
        engine
            .run_module(&mut ctx, m.clone())
            .ok()
            .and_then(Value::as_number),
        Some(2.0)
    );
    assert_eq!(
        engine
            .run_module(&mut ctx, m.clone())
            .ok()
            .and_then(Value::as_number),
        Some(2.0)
    );
    assert_eq!(
        engine.run_module(&mut ctx, m).err(),
        Some(Error::ModuleLimitExceeded)
    );
}

#[test]
fn recursive_reentrancy_preserves_outer_frame_across_gc() {
    let engine = Engine::builder()
        .instruction_budget(200_000)
        .stack_limit(128)
        .build();
    let mut ctx = engine.create_context().unwrap();

    let cb_engine = Engine::builder()
        .instruction_budget(200_000)
        .stack_limit(128)
        .build();
    Engine::register_native(
        &mut ctx,
        "bounce",
        2,
        Engine::make_host_callback(move |ctx, _this, args| {
            let fn_val = args.first().copied().unwrap_or(Value::UNDEFINED);
            let n = args.get(1).and_then(|v| v.as_number()).unwrap_or(0.0) as i32;
            // Generamos basura y forzamos GC mientras el marco JS externo tiene strings y objetos vivos.
            for _ in 0..32 {
                let _ = ctx.alloc_string_utf8("basura-temporal-para-gc-reentrante")?;
            }
            let _ = ctx.collect_garbage();
            if n <= 0 {
                return Ok(Value::from_int32(0));
            }
            cb_engine
                .call_function(ctx, fn_val, Value::UNDEFINED, &[Value::from_int32(n - 1)])
                .map_err(|e| match e {
                    Error::BudgetExceeded => negu_engine::VmError::BudgetExceeded,
                    Error::StackOverflow => negu_engine::VmError::StackOverflow,
                    Error::Interrupted => negu_engine::VmError::Interrupted,
                    Error::OutOfMemory => negu_engine::VmError::OutOfMemory,
                    _ => negu_engine::VmError::TypeError,
                })
        }),
    )
    .unwrap();

    let src = "\
        function step(n) {
            var keep = { tag: 'vivo-' + n, val: n };
            if (n === 0) {
                return keep.tag;
            }
            var inner = bounce(step, n);
            return keep.tag + '|' + inner;
        }
        step(4);";
    let res = engine.eval_in(&mut ctx, src).unwrap();
    assert_eq!(ctx.format_value(res), "vivo-4|vivo-3|vivo-2|vivo-1|vivo-0");
}

#[test]
fn reentrant_calls_share_instruction_budget_and_stack_limit() {
    let budget_engine = Engine::builder()
        .instruction_budget(35)
        .stack_limit(64)
        .build();
    let mut ctx = budget_engine.create_context().unwrap();

    let inner_budget = Engine::builder()
        .instruction_budget(50_000)
        .stack_limit(64)
        .build();
    Engine::register_native(
        &mut ctx,
        "loop_reenter",
        1,
        Engine::make_host_callback(move |ctx, _this, args| {
            let fn_val = args.first().copied().unwrap_or(Value::UNDEFINED);
            inner_budget
                .call_function(ctx, fn_val, Value::UNDEFINED, &[])
                .map_err(|e| match e {
                    Error::BudgetExceeded => negu_engine::VmError::BudgetExceeded,
                    Error::StackOverflow => negu_engine::VmError::StackOverflow,
                    _ => negu_engine::VmError::TypeError,
                })
        }),
    )
    .unwrap();

    let err = budget_engine
        .eval_in(
            &mut ctx,
            "function inf() { return loop_reenter(inf); } inf();",
        )
        .err();
    assert_eq!(err, Some(Error::BudgetExceeded));

    let stack_engine = Engine::builder()
        .instruction_budget(500_000)
        .stack_limit(10)
        .build();
    let mut sctx = stack_engine.create_context().unwrap();
    let inner_stack = Engine::builder()
        .instruction_budget(500_000)
        .stack_limit(10)
        .build();
    Engine::register_native(
        &mut sctx,
        "recurse",
        1,
        Engine::make_host_callback(move |ctx, _this, args| {
            let fn_val = args.first().copied().unwrap_or(Value::UNDEFINED);
            inner_stack
                .call_function(ctx, fn_val, Value::UNDEFINED, &[])
                .map_err(|e| match e {
                    Error::StackOverflow => negu_engine::VmError::StackOverflow,
                    Error::UncaughtException { name, .. } if name == "RangeError" => {
                        negu_engine::VmError::StackOverflow
                    }
                    Error::BudgetExceeded => negu_engine::VmError::BudgetExceeded,
                    _ => negu_engine::VmError::TypeError,
                })
        }),
    )
    .unwrap();

    let serr = stack_engine
        .eval_in(
            &mut sctx,
            "function deep() { return recurse(deep); } deep();",
        )
        .err();
    assert!(matches!(
        serr,
        Some(Error::UncaughtException { ref name, .. }) if name == "RangeError"
    ));
}
