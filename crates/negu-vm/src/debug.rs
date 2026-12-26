//! Inspección síncrona controlada por el host. Los préstamos caducan al volver a la VM.
use core::ops::ControlFlow;
use negu_bytecode::VerifiedModule;
use negu_runtime::Value;

/// Vista del marco activo antes de ejecutar la instrucción en `pc`.
pub struct DebugFrame<'a> {
    pub module_id: u32,
    pub function: u32,
    pub pc: usize,
    pub depth: usize,
    pub registers: &'a [Value],
    pub accumulator: Value,
    pub module: &'a VerifiedModule,
}

impl DebugFrame<'_> {
    /// Línea y columna de la sentencia, si el productor conservó la sección DEBUG.
    pub fn location(&self) -> Option<(u32, u32)> {
        self.module
            .lookup_location(self.function, u32::try_from(self.pc).ok()?)
    }
}

pub(crate) type DebugHook = dyn FnMut(DebugFrame<'_>) -> ControlFlow<()>;
