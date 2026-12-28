#![cfg(feature = "compiler")]

#[cfg(feature = "nano")]
use std::sync::Arc;

use negu_engine::{Engine, Error, ExecutionTier, Value};

#[test]
fn f5_t0_preserves_scalar_edge_cases_and_observables() {
    let src = r#"
        var log = [];
        var vo = { valueOf: function() { log.push("v"); return 7; } };
        var tp = { [Symbol.toPrimitive]: function(h) { log.push("p:" + h); return 3; } };
        var minInt = -2147483648;
        var out = [
            Object.is(-0, 0 * -1),
            Object.is(-0, -(0)),
            1 / -0,
            minInt / -1,
            minInt % -1,
            Object.is(minInt % -1, -0),
            (0 / 0) === (0 / 0),
            (2147483647 + 1),
            (2147483647 + 1) | 0,
            (-1) >>> 0,
            vo + 1,
            tp * 2,
            1 == 1,
            1 === 1,
            1 !== 2,
            (1 < 2) && (2 <= 2) && (3 > 2) && (3 >= 3),
            log.join(",")
        ];
        JSON.stringify(out);
    "#;
    let mut results = Vec::new();
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .instruction_budget(200_000)
            .execution_tier(tier)
            .build();
        let mut ctx = engine.create_context().unwrap();
        let val = engine.eval_in(&mut ctx, src).unwrap();
        results.push(ctx.format_value(val));
    }
    assert_eq!(results[0], results[1]);
    assert!(results[0].starts_with("[true,true,null,2147483648,0,true,false,2147483648,-2147483648,4294967295,8,6,true,true,true,true,\"v,p:number\"]"));
}

#[test]
fn f5_t0_host_controls_budget_stack_interrupts_reentrancy_and_pools() {
    let engine = Engine::builder()
        .instruction_budget(200)
        .stack_limit(16)
        .execution_tier(ExecutionTier::T0)
        .build();
    let mut ctx = engine.create_context().unwrap();

    // Presupuesto y cancelación previa.
    assert_eq!(
        engine.eval_in(&mut ctx, "while(true){}").err(),
        Some(Error::BudgetExceeded)
    );
    let irq = ctx.interrupt_handle();
    irq.request_interrupt();
    assert_eq!(
        engine.eval_in(&mut ctx, "1 + 2;").err(),
        Some(Error::Interrupted)
    );
    irq.clear();

    // Límite de pila.
    assert!(matches!(
        engine.eval_in(&mut ctx, "function r(n){ return r(n+1) + 1; } r(0);"),
        Err(Error::UncaughtException { ref name, .. }) if name == "RangeError"
    ));

    // Reentrada JS -> host -> JS con finally y captura viva bajo GC.
    let big_engine = Engine::builder()
        .instruction_budget(500_000)
        .stack_limit(32)
        .execution_tier(ExecutionTier::T0)
        .build();
    let mut ctx2 = big_engine.create_context().unwrap();
    let irq2 = ctx2.interrupt_handle();
    let irq_cb = irq2.clone();
    let bridge_eng = Engine::builder()
        .instruction_budget(50_000)
        .execution_tier(ExecutionTier::T0)
        .build();
    Engine::register_native(
        &mut ctx2,
        "hostBridge",
        1,
        Engine::make_host_callback(move |c, _, args| {
            let f = args[0];
            c.collect_garbage();
            bridge_eng
                .call_function(c, f, Value::UNDEFINED, &[Value::from_int32(5)])
                .map_err(|_| negu_engine::VmError::TypeError)
        }),
    )
    .unwrap();
    Engine::register_native(
        &mut ctx2,
        "tripIrq",
        0,
        Engine::make_host_callback(move |_, _, _| {
            irq_cb.request_interrupt();
            Ok(Value::UNDEFINED)
        }),
    )
    .unwrap();
    let val = big_engine
        .eval_in(
            &mut ctx2,
            r#"
            var fin = 0;
            function outer(x) {
                let cap = x * 2;
                try {
                    return hostBridge(function(y) { return cap + y; });
                } finally {
                    fin = 1;
                }
            }
            JSON.stringify([outer(10), fin]);
            "#,
        )
        .unwrap();
    assert_eq!(ctx2.format_value(val), "[25,1]");

    // Interrupción en método nativo largo (`join`).
    assert_eq!(
        big_engine
            .eval_in(
                &mut ctx2,
                "var arr = []; for (var i = 0; i < 400; i++) arr.push('x'); tripIrq(); arr.join(',');",
            )
            .err(),
        Some(Error::Interrupted)
    );
    irq2.clear();

    // Límite de profundidad nativa (`max_native_depth`).
    let mut ctx_nd = big_engine
        .create_context()
        .unwrap()
        .with_max_native_depth(4);
    let nd_eng = Engine::builder()
        .instruction_budget(50_000)
        .execution_tier(ExecutionTier::T0)
        .build();
    Engine::register_native(
        &mut ctx_nd,
        "reenter",
        1,
        Engine::make_host_callback(move |c, _, args| {
            let f = args[0];
            nd_eng
                .call_function(c, f, Value::UNDEFINED, &[])
                .map_err(|e| match e {
                    Error::StackOverflow => negu_engine::VmError::StackOverflow,
                    Error::UncaughtException {
                        name,
                        message,
                        stack,
                    } => negu_engine::VmError::UncaughtException {
                        name,
                        message,
                        stack,
                    },
                    _ => negu_engine::VmError::TypeError,
                })
        }),
    )
    .unwrap();
    assert!(matches!(
        big_engine.eval_in(&mut ctx_nd, "function loop(){ return reenter(loop); } loop();"),
        Err(Error::UncaughtException { ref name, .. }) if name == "RangeError"
    ));

    // Pools no retienen referencias tras `collect_garbage`.
    let _ = ctx2.collect_garbage();
    let before = ctx2.heap_diagnostics();
    let prog = big_engine
        .install_module(
            &mut ctx2,
            big_engine
                .load_nbc(
                    &big_engine
                        .compile_to_nbc("const tmp = { k: 1, s: 'pool-check' }; tmp.k;")
                        .unwrap(),
                )
                .unwrap(),
        )
        .unwrap();
    for _ in 0..50 {
        assert_eq!(
            big_engine.invoke(&mut ctx2, prog).unwrap().as_number(),
            Some(1.0)
        );
    }
    big_engine.uninstall(&mut ctx2, prog).unwrap();
    let _ = ctx2.collect_garbage();
    let after = ctx2.heap_diagnostics();
    assert_eq!(after.live_objects, before.live_objects);
    assert_eq!(after.live_strings, before.live_strings);

    // Nano dinámico comparte las rutas rápidas escalares sin errores.
    #[cfg(feature = "nano")]
    {
        let mut nano = negu_engine::Nano::new(200_000, negu_engine::HeapConfig::default()).unwrap();
        let bytes = big_engine
            .compile_to_nbc_compact(
                "var s = 0; for (var i = 0; i < 1000; i++) s += (i * 3) % 7; s;",
            )
            .unwrap();
        assert_eq!(
            nano.run(Arc::from(bytes)).unwrap().as_number(),
            Some(2999.0)
        );
    }
}

#[test]
fn object_is_uses_primitive_content_after_coercion() {
    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder().execution_tier(tier).build();
        let mut ctx = engine.create_context().unwrap();
        let src = "function inc(x){return x+1;} Object.is(inc('4'),'41') && Object.is(0/0,0/0) && !Object.is(0,-0) && !Object.is({},{});";
        let result = engine.eval_in(&mut ctx, src).unwrap();
        assert_eq!(result.raw_bits(), Value::TRUE.raw_bits());
    }
}
