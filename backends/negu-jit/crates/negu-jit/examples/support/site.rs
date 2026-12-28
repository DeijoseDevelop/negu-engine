use negu_engine::{
    VerifiedModule,
    deopt::{LeafExit, LeafState},
};
use negu_jit::{CompiledFnId, JitConfig, JitEngine, JitError, JitOutcome};
use std::sync::Arc;
const GUARD_LIMIT: u64 = 2;

enum Status {
    Observing,
    Ready(CompiledFnId),
    Rejected(JitError),
    Unstable,
}

// Una posición por instancia del ensayo. Arc conserva la identidad y versión
// de la imagen mientras haya código que dependa de ella.
pub struct Site {
    pub publish_ns: u64,
    pub peak_bytes: usize,
    pub image: Arc<VerifiedModule>,
    pub function: u32,
    pub jit: JitEngine,
    status: Status,
    threshold: u64,
    pub completed: u64,
    pub work: u64,
    pub first_native: Option<u64>,
    pub retired_bytes: usize,
}

impl Site {
    pub fn new(
        image: Arc<VerifiedModule>,
        function: u32,
        config: JitConfig,
        threshold: u64,
    ) -> Self {
        Self {
            publish_ns: 0,
            peak_bytes: 0,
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

    pub fn observe(&mut self, cost: u64) {
        self.completed += 1;
        if matches!(self.status, Status::Observing) {
            self.work += cost;
        }
    }

    pub fn rejection(&self) -> String {
        match &self.status {
            Status::Rejected(e) => e.to_string(),
            Status::Unstable => "guardas".into(),
            _ => String::new(),
        }
    }

    pub fn enter(&mut self, leaf: &mut LeafState<'_>) -> LeafExit {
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
            && (self.threshold == 0 || self.work >= 4 * size)
        {
            let start = std::time::Instant::now();
            self.status = match self.jit.compile_function(leaf.module, leaf.function) {
                Ok(id) => Status::Ready(id),
                Err(err) => Status::Rejected(err),
            };
            self.publish_ns = start.elapsed().as_nanos() as u64;
            self.peak_bytes =
                self.jit.stats().code_bytes_used + self.jit.stats().metadata_bytes_used;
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
