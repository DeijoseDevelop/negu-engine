//! Barrido funcional de promoción por entrada. La captura T0 y el contador
//! de pasos instrumentan las decisiones, no sirven para comparar latencias.
use negu_engine::{Engine, ExecutionTier, VerifiedModule, deopt::*};
use negu_jit::{CompiledFnId, JitConfig, JitEngine, JitError, JitOutcome};
use std::{cell::Cell, ops::ControlFlow, rc::Rc, sync::Arc};

const BUDGET: usize = 100_000;
const CALLS: u64 = 256;
const GUARD_LIMIT: u64 = 2;

enum Status {
    Observing,
    Ready(CompiledFnId),
    Rejected(JitError),
    Unstable,
}

// Una posición por instancia del ensayo. Arc conserva la identidad y versión
// de la imagen mientras haya código que dependa de ella.
struct Site {
    image: Arc<VerifiedModule>,
    function: u32,
    jit: JitEngine,
    status: Status,
    threshold: u64,
    completed: u64,
    work: u64,
    first_native: Option<u64>,
    retired_bytes: usize,
}

impl Site {
    fn new(image: Arc<VerifiedModule>, function: u32, config: JitConfig, threshold: u64) -> Self {
        Self {
            image,
            function,
            jit: JitEngine::new(config),
            status: Status::Observing,
            threshold,
            completed: 0,
            work: 0,
            first_native: None,
            retired_bytes: 0,
        }
    }

    fn retire(&mut self) {
        let stats = self.jit.stats();
        self.retired_bytes += stats.metadata_bytes_used + stats.code_bytes_used;
        self.jit.retire_all();
        self.status = Status::Unstable;
    }

    fn enter(&mut self, leaf: &mut LeafState<'_>) -> LeafExit {
        if !std::ptr::eq(leaf.module, self.image.as_ref()) || leaf.function != self.function {
            // Una entrada de otra versión o función no hereda el código
            // ni el historial de la posición anterior.
            if matches!(self.status, Status::Ready(_)) {
                self.retire();
            }
            return LeafExit::Fallback;
        }
        let size = u64::from(self.image.functions()[self.function as usize].code_len);
        if matches!(self.status, Status::Observing)
            && self.completed >= self.threshold
            && self.work >= 4 * size
        {
            self.status = match self.jit.compile_function(leaf.module, leaf.function) {
                Ok(id) => Status::Ready(id),
                Err(err) => Status::Rejected(err),
            };
        }
        let Status::Ready(id) = self.status else {
            return LeafExit::Fallback;
        };
        let outcome = self
            .jit
            .execute(
                id,
                leaf.regs,
                &mut leaf.acc,
                &mut leaf.budget,
                Some(leaf.interrupt),
            )
            .unwrap();
        self.first_native.get_or_insert(self.completed + 1);
        match outcome {
            JitOutcome::Return(_) => LeafExit::Return,
            JitOutcome::Interrupt { .. } => LeafExit::Interrupt,
            JitOutcome::Deopt { pc } => {
                if self.jit.stats().deopt_exits >= GUARD_LIMIT {
                    self.retire();
                }
                LeafExit::Resume(pc)
            }
        }
    }
}

fn run(body: &str, argument: &str, threshold: u64, config: JitConfig, calls: u64) -> Site {
    let source = format!("function f(x){{{body}}} f({argument});");
    let engine = Engine::builder()
        .execution_tier(ExecutionTier::T0)
        .instruction_budget(BUDGET)
        .build();
    let module = engine
        .load_nbc(&engine.compile_to_nbc(&source).unwrap())
        .unwrap();
    let mut oracle = engine.create_context().unwrap();
    let mut ctx = engine.create_context().unwrap();
    let mut site = Site::new(module.clone(), 1, config, threshold);
    let point = *StackMap::build(&module)
        .unwrap()
        .entries()
        .iter()
        .find(|p| p.function == site.function && p.pc == 0)
        .unwrap();
    let id = ctx.load_module(module.clone()).unwrap();
    let control = oracle.load_module(module).unwrap();
    let steps = Rc::new(Cell::new(0u64));
    let count = steps.clone();
    ctx.set_debug_hook(move |frame| {
        if frame.function == point.function {
            count.set(count.get() + 1);
        }
        ControlFlow::Continue(())
    });
    for i in 0..calls {
        let index = negu_engine::Value::from_int32(i as i32);
        ctx.set_global("index", index).unwrap();
        oracle.set_global("index", index).unwrap();
        let expected_state = capture_deopt_at(&mut oracle, control, point, BUDGET).unwrap();
        let (expected, remaining) = execute_from_deopt(expected_state).unwrap();
        let mut state = capture_deopt_at(&mut ctx, id, point, BUDGET).unwrap();
        steps.set(0);
        state.run_leaf(|leaf| site.enter(leaf)).unwrap();
        let (actual, left) = execute_from_deopt(state).unwrap();
        assert_eq!(
            (ctx.format_value(actual), left),
            (oracle.format_value(expected), remaining)
        );
        site.completed += 1;
        if matches!(site.status, Status::Observing) {
            site.work += steps.get();
        }
    }
    site
}

fn enabled() -> JitConfig {
    JitConfig {
        enabled: true,
        max_compiled_functions: 1,
        ..Default::default()
    }
}

fn main() {
    println!(
        "case,threshold,calls,bytecode,observed_steps,first_native,attempts,entries,deopts,retired_bytes,live_bytes,rejection"
    );
    for (name, body, arg, calls) in [
        ("cold", "return x+1;", "4", 1),
        ("tiny", "return x+1;", "4", CALLS),
        (
            "sum",
            "let s=0;while(x>0){s=s+x;x=x-1;}return s;",
            "100",
            CALLS,
        ),
        ("mixed", "return x+1;", "index<128?4:'4'", CALLS),
    ] {
        for threshold in [1, 8, 32, 128, 512] {
            let site = run(body, arg, threshold, enabled(), calls);
            let stats = site.jit.stats();
            let reason = match &site.status {
                Status::Rejected(e) => e.to_string(),
                Status::Unstable => "guardas".into(),
                _ => String::new(),
            };
            println!(
                "{name},{threshold},{calls},{},{},{},{},{},{},{},{},{reason}",
                site.image.functions()[1].code_len,
                site.work,
                site.first_native.unwrap_or(0),
                stats.compile_attempts,
                stats.native_entries,
                stats.deopt_exits,
                site.retired_bytes,
                stats.code_bytes_used + stats.metadata_bytes_used
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn later_entry_and_retirement() {
        let hot = run("return x+1;", "4", 32, enabled(), 64);
        assert_eq!(hot.first_native, Some(33));
        assert_eq!(hot.jit.stats().native_entries, 32);
        let mixed = run("return x+1;", "index<40?4:'4'", 32, enabled(), 128);
        assert_eq!(mixed.jit.stats().compile_attempts, 1);
        assert_eq!(mixed.jit.stats().deopt_exits, 2);
        assert!(mixed.retired_bytes > 0);
        assert_eq!(
            mixed.jit.stats().code_bytes_used + mixed.jit.stats().metadata_bytes_used,
            0
        );
    }
    #[test]
    fn changed_image_invalidates_code_even_at_the_same_index() {
        let mut site = run("return x+1;", "4", 8, enabled(), 32);
        let engine = Engine::builder().execution_tier(ExecutionTier::T0).build();
        let new_image = engine
            .load_nbc(
                &engine
                    .compile_to_nbc("function f(x){return x-1;} f(4);")
                    .unwrap(),
            )
            .unwrap();
        let mut ctx = engine.create_context().unwrap();
        let point = *StackMap::build(&new_image)
            .unwrap()
            .entries()
            .iter()
            .find(|p| p.function == 1 && p.pc == 0)
            .unwrap();
        let id = ctx.load_module(new_image).unwrap();
        let mut state = capture_deopt_at(&mut ctx, id, point, BUDGET).unwrap();
        let before = site.jit.stats().native_entries;
        state.run_leaf(|leaf| site.enter(leaf)).unwrap();
        assert_eq!(execute_from_deopt(state).unwrap().0.as_int32(), Some(3));
        assert_eq!(site.jit.stats().native_entries, before);
        assert_eq!(site.jit.stats().compiled_fns, 0);
        assert!(site.retired_bytes > 0);
    }

    #[test]
    fn rejection_is_sticky() {
        let site = run(
            "return x+1;",
            "4",
            8,
            JitConfig {
                max_code_bytes: 0,
                ..enabled()
            },
            128,
        );
        assert!(matches!(
            site.status,
            Status::Rejected(JitError::CodeBudgetExceeded)
        ));
        assert_eq!(site.jit.stats().compile_attempts, 1);
        assert_eq!(site.jit.stats().native_entries, 0);
    }
}
