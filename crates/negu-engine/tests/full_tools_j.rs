#![cfg(feature = "full")]

//! Pruebas de cierre de la etapa `J` (`J1`–`J5`, `ADR-0078`):
//! localización original con `SourceMap`, perfilado de memoria/GC con reloj
//! inyectado, sesiones pausables/reanudables en T0 y T1, contextos no
//! reanudables y activación/retirada cooperativa.

use std::cell::Cell;
use std::ops::ControlFlow;
use std::rc::Rc;

use negu_engine::{
    AllocCategory, DebugStepMode, DebugStopReason, Engine, Error, ExecutionTier, GcCycleStats,
    Observer, RunOutcome, SourceMap, Value,
};

struct NoopObs;
impl Observer for NoopObs {
    fn on_gc_cycle(&mut self, _stats: GcCycleStats) {}
    fn on_sample(&mut self, _mod_id: u32, _fn_idx: u32, _pc: usize) {}
}

#[test]
fn j2_j3_location_memory_profile_clock_and_incomplete_maps() {
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T1)
        .instruction_budget(200_000)
        .build();
    let src = "function hot(n) {\n  let arr = [];\n  for (let i = 0; i < n; i++) { arr.push({ v: i }); }\n  return arr.length;\n}\nhot(25);\n";
    let map = SourceMap::parse(
        r#"{"version":3,"sources":["src/app.ts"],"names":["hot"],"mappings":"AAAAA;AACA;AACA"}"#,
    )
    .expect("source map");

    let mut ctx = engine.create_context().expect("context");
    let tick = Rc::new(Cell::new(0.0f64));
    let tick_cb = Rc::clone(&tick);
    ctx.set_clock(Rc::new(move || {
        let cur = tick_cb.get();
        tick_cb.set(cur + 1.5);
        cur
    }));
    ctx.set_alloc_profiling(true);
    ctx.set_tier1_counters_enabled(true);
    assert!(ctx.has_alloc_profiling());

    let (bytes, locals) = engine.compile_to_nbc_with_locals(src).expect("compile");
    let mod_v = engine.load_nbc(&bytes).expect("load");
    let id = engine
        .load_module_with_debug(&mut ctx, mod_v, Some(map), Some(locals))
        .expect("load debug");
    let out = engine
        .debug_start_loaded(&mut ctx, id, &[], DebugStepMode::Continue)
        .expect("run");
    let RunOutcome::Completed(val) = out else {
        panic!("debió completar");
    };
    assert_eq!(val.as_number(), Some(25.0));

    let _ = ctx.collect_garbage();
    let mem = ctx.memory_profile();
    assert!(mem.maps_complete);
    assert!(
        mem.total_gc_pause_us > 0,
        "pause_us={}",
        mem.total_gc_pause_us
    );
    assert!(mem.allocations.get(AllocCategory::Ordinary).count > 0);
    assert!(mem.allocations.get(AllocCategory::Array).count > 0);
    assert!(!mem.site_allocations.is_empty());
    assert!(
        mem.site_allocations.iter().any(|s| {
            s.location.as_ref().is_some_and(|l| {
                l.has_debug_info
                    && l.has_source_map
                    && l.orig_source.as_deref() == Some("src/app.ts")
            })
        }),
        "ningún sitio resuelto con SourceMap"
    );
    assert!(
        mem.tier1_stats.get_hits
            + mem.tier1_stats.get_misses
            + mem.tier1_stats.set_hits
            + mem.tier1_stats.set_misses
            > 0
    );

    // Módulo compacto sin DEBUG ni SourceMap degrada sin fallar e informa `maps_complete == false`.
    let mut ctx2 = engine.create_context().expect("context 2");
    ctx2.set_alloc_profiling(true);
    let compact = engine.compile_to_nbc_compact(src).expect("compact");
    let m2 = engine.load_nbc(&compact).expect("load compact");
    assert_eq!(
        engine.run_module(&mut ctx2, m2).expect("run").as_number(),
        Some(25.0)
    );
    let mem2 = ctx2.memory_profile();
    assert!(!mem2.maps_complete);

    // SourceMap inválido devuelve error recuperable.
    assert!(SourceMap::parse(r#"{"version":2,"sources":[],"mappings":""}"#).is_err());
}

#[test]
fn j4_pause_step_gc_and_resume_match_continuous_in_t0_and_t1() {
    let src = "\
function inner(a) {\n\
  let x = a + 1;\n\
  { let x = a * 2; a = x; }\n\
  return x + a;\n\
}\n\
let total = 0;\n\
for (let i = 1; i <= 4; i++) { total += inner(i); }\n\
total;\n";

    for tier in [ExecutionTier::T0, ExecutionTier::T1] {
        let engine = Engine::builder()
            .execution_tier(tier)
            .instruction_budget(50_000)
            .build();
        let (bytes, locals) = engine.compile_to_nbc_with_locals(src).expect("compile");
        let module = engine.load_nbc(&bytes).expect("load");

        // Ejecución continua de referencia.
        let mut ref_ctx = engine.create_context().expect("ref ctx");
        let expected_val = engine
            .run_module(&mut ref_ctx, module.clone())
            .expect("ref run");
        let expected_budget = ref_ctx.last_budget_left;

        // Encontrar un breakpoint válido dentro de `inner` (función 1).
        let bp_pc = negu_engine::deopt::StackMap::build(&module)
            .expect("stackmap")
            .entries()
            .iter()
            .find(|e| e.function == 1 && e.pc > 0)
            .expect("breakpoint en fn 1")
            .pc as usize;

        let mut ctx = engine.create_context().expect("dbg ctx");
        let mod_id = engine
            .load_module_with_debug(&mut ctx, module, None, Some(locals))
            .expect("load dbg");

        let mut session = match engine
            .debug_start_loaded(
                &mut ctx,
                mod_id,
                &[(mod_id, 1, bp_pc)],
                DebugStepMode::Continue,
            )
            .expect("start")
        {
            RunOutcome::Paused(s) => s,
            RunOutcome::Completed(_) => panic!("debió detenerse en breakpoint ({tier:?})"),
        };
        assert_eq!(
            session.stop_reason(),
            DebugStopReason::Breakpoint {
                mod_id,
                fn_idx: 1,
                pc: bp_pc,
            }
        );
        assert!(session.depth() >= 2);
        let _ = session.frame().local_bindings();
        let _ = session.collect_garbage();

        // StepInto → StepOver → StepOut → Continue hasta finalizar.
        let mut outcome = session.step_into().expect("step_into");
        let mut steps = 0usize;
        while let RunOutcome::Paused(mut s) = outcome {
            steps += 1;
            let _ = s.collect_garbage();
            outcome = match steps {
                1 => s.step_over().expect("step_over"),
                2 => s.step_out().expect("step_out"),
                _ => {
                    s.remove_breakpoint(mod_id, 1, bp_pc);
                    s.continue_run().expect("continue")
                }
            };
        }
        let RunOutcome::Completed(val) = outcome else {
            panic!("debió completar");
        };
        assert_eq!(val.raw_bits(), expected_val.raw_bits(), "valor ({tier:?})");
        assert_eq!(ctx.last_budget_left, expected_budget, "budget ({tier:?})");
    }

    // `ControlFlow::Break` sigue significando `Error::Interrupted`.
    let e = Engine::new(10_000);
    let mut c = e.create_context().expect("ctx");
    c.set_debug_hook(|_| ControlFlow::Break(()));
    assert_eq!(e.eval_in(&mut c, "1 + 2;").err(), Some(Error::Interrupted));
}

#[test]
fn j4_non_resumable_contexts_fail_explicitly() {
    let engine = Engine::new(10_000);
    let mut ctx = engine.create_context().expect("ctx");
    let irq = ctx.interrupt_handle();
    irq.request_interrupt();
    let err = engine
        .debug_start_source(&mut ctx, "1 + 2;", None, DebugStepMode::Continue)
        .err()
        .expect("debió rechazar contexto interrumpido");
    assert!(matches!(err, Error::NonResumable(_)), "err={err:?}");
    irq.clear();

    // Reentrada activa desde un callback del host no es reanudable.
    let mut ctx2 = engine.create_context().expect("ctx2");
    Engine::register_native(
        &mut ctx2,
        "probe",
        0,
        Engine::make_host_callback(|inner, _, _| {
            assert!(inner.check_resumable().is_err());
            Ok(Value::TRUE)
        }),
    )
    .expect("probe");
    assert_eq!(
        engine
            .eval_in(&mut ctx2, "probe();")
            .expect("eval")
            .as_bool(),
        Some(true)
    );

    // Contexto Nano no es reanudable.
    #[cfg(feature = "nano")]
    {
        let nc = negu_engine::VmContext::nano(negu_engine::HeapConfig::default()).expect("nano");
        assert!(nc.check_resumable().is_err());
    }
}

#[test]
fn j5_repeated_attach_detach_and_cooperative_cross_thread_control() {
    let engine = Engine::new(50_000);
    let mut ctx = engine.create_context().expect("ctx");
    let map = SourceMap::parse(r#"{"version":3,"sources":["x.js"],"names":[],"mappings":"AAAA"}"#)
        .expect("map");
    let (bytes, locals) = engine
        .compile_to_nbc_with_locals("var s = 0; for (var i = 0; i < 10; i++) s += i; s;")
        .expect("compile");
    let module = engine.load_nbc(&bytes).expect("load");
    let mod_id = ctx.load_module(module).expect("load mod");

    let _ = ctx.collect_garbage();
    let baseline_bytes = ctx.heap.allocated_bytes();
    for _ in 0..100 {
        ctx.set_observer(Box::new(NoopObs), 64);
        ctx.set_debug_hook(|_| ControlFlow::Continue(()));
        ctx.set_alloc_profiling(true);
        ctx.attach_source_map(mod_id, map.clone());
        ctx.attach_debug_locals(mod_id, locals.clone());
        ctx.clear_debug_hook();
        ctx.clear_observer();
        ctx.set_alloc_profiling(false);
        assert!(ctx.detach_source_map(mod_id).is_some());
        assert!(ctx.detach_debug_locals(mod_id).is_some());
    }
    let _ = ctx.collect_garbage();
    assert!(!ctx.has_observer());
    assert!(!ctx.has_debug_hook());
    assert!(!ctx.has_alloc_profiling());
    assert_eq!(ctx.heap.allocated_bytes(), baseline_bytes);

    // Petición cooperativa desde otro hilo vía `ToolControlHandle` (sin mutar `VmContext`).
    let handle = ctx.tool_control_handle();
    let t = std::thread::spawn(move || {
        handle.request_pause();
        handle.request_detach_observer();
    });
    t.join().expect("join");

    ctx.set_observer(Box::new(NoopObs), 64);
    let long_src = "var sum = 0; for (var i = 0; i < 5000; i++) { sum += i; } sum;";
    let (lb, _) = engine
        .compile_to_nbc_with_locals(long_src)
        .expect("compile");
    let lm = engine.load_nbc(&lb).expect("load");
    let lid = ctx.load_module(lm).expect("load id");
    let out = engine
        .debug_start_loaded(&mut ctx, lid, &[], DebugStepMode::Continue)
        .expect("debug run");
    let RunOutcome::Paused(session) = out else {
        panic!("debió pausar por petición cooperativa");
    };
    assert_eq!(session.stop_reason(), DebugStopReason::CooperativeRequest);
    session.abort();
    assert!(!ctx.has_observer());
}
