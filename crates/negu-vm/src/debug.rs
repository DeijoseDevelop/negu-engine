//! Inspección síncrona controlada por el host. Los préstamos caducan al volver a la VM.
pub use crate::source_map::{OriginalLocation, SourceMap};
use alloc::{string::String, vec::Vec};
#[derive(Clone, Debug, Default)]
pub struct DebugLocalInfo {
    pub fn_locals: Vec<Vec<(String, u16)>>,
}
use core::ops::ControlFlow;
use negu_bytecode::VerifiedModule;
use negu_runtime::Value;

/// Vista del marco activo antes de ejecutar la instrucción en `pc`.
pub struct DebugFrame<'a> {
    pub(crate) heap: &'a negu_gc::Heap,
    pub(crate) source_map: Option<&'a SourceMap>,
    pub(crate) locals_info: Option<&'a [(String, u16)]>,
    pub module_id: u32,
    pub function: u32,
    pub pc: usize,
    pub depth: usize,
    pub registers: &'a [Value],
    pub accumulator: Value,
    pub module: &'a VerifiedModule,
}

impl<'a> DebugFrame<'a> {
    pub fn original_location(&self) -> Option<OriginalLocation<'a>> {
        let (l, c) = self.location()?;
        self.source_map?.lookup(l, c)
    }
    fn local(&self, reg: u16) -> Option<Value> {
        let value = *self.registers.get(reg as usize)?;
        Some(
            value
                .as_object()
                .and_then(|h| self.heap.get_upvalue(h).ok())
                .unwrap_or(value),
        )
    }
    pub fn local_by_name(&self, name: &str) -> Option<Value> {
        let (_, r) = self.locals_info?.iter().find(|(n, _)| n == name)?;
        self.local(*r)
    }
    pub fn locals(&self) -> Vec<(&'a str, Value)> {
        self.locals_info
            .unwrap_or_default()
            .iter()
            .filter_map(|(n, r)| Some((n.as_str(), self.local(*r)?)))
            .collect()
    }

    /// Línea y columna de la sentencia, si el productor conservó la sección DEBUG.
    pub fn location(&self) -> Option<(u32, u32)> {
        self.module
            .lookup_location(self.function, u32::try_from(self.pc).ok()?)
    }
}

pub(crate) type DebugHook = dyn FnMut(DebugFrame<'_>) -> ControlFlow<()>;
