#![cfg(feature = "compiler")]

use std::cell::RefCell;
use std::rc::Rc;

use negu_engine::{Engine, GcCycleStats, Observer};

struct RecordingObserver {
    gc_cycles: Rc<RefCell<Vec<GcCycleStats>>>,
    samples: Rc<RefCell<usize>>,
}

impl Observer for RecordingObserver {
    fn on_gc_cycle(&mut self, stats: GcCycleStats) {
        self.gc_cycles.borrow_mut().push(stats);
    }

    fn on_sample(&mut self, _mod_id: u32, _fn_idx: u32, _pc: usize) {
        *self.samples.borrow_mut() += 1;
    }
}

#[test]
fn observer_records_gc_cycles_samples_and_diagnostics() {
    let engine = Engine::builder()
        .instruction_budget(500_000)
        .heap_limit(256 * 1024)
        .build();
    let mut ctx = engine.create_context().unwrap();
    let gc_cycles = Rc::new(RefCell::new(Vec::new()));
    let samples = Rc::new(RefCell::new(0usize));
    ctx.set_observer(
        Box::new(RecordingObserver {
            gc_cycles: Rc::clone(&gc_cycles),
            samples: Rc::clone(&samples),
        }),
        256,
    );

    // Fuerza ciclos automáticos de GC al superar el umbral inicial del heap.
    let v = engine
        .eval_in(
            &mut ctx,
            r#"
            let s = 0;
            for (let i = 0; i < 4000; i++) {
                let o = { a: i, b: i + 1 };
                s += o.a;
            }
            s;
            "#,
        )
        .unwrap();
    assert_eq!(v.as_number(), Some(7_998_000.0));
    let auto_cycles = gc_cycles.borrow().len();
    assert!(
        auto_cycles >= 1,
        "se esperaba al menos un ciclo automático de GC observado"
    );

    let _ = ctx.collect_garbage();

    let diag = Engine::heap_diagnostics(&ctx);
    assert!(diag.total_collections >= 2);
    assert_eq!(gc_cycles.borrow().len(), diag.total_collections as usize);
    assert!(diag.shapes_count >= 1);
    assert!(diag.last_cycle.is_some());
    assert!(*samples.borrow() > 0);
}
