//! Inspección síncrona controlada por el host. Los préstamos caducan al volver a la VM.
pub use crate::source_map::{OriginalLocation, SourceMap};
use alloc::vec::Vec;
pub use negu_bytecode::LocalVarSpan;
#[derive(Clone, Debug, Default)]
pub struct DebugLocalInfo {
    pub fn_locals: Vec<Vec<LocalVarSpan>>,
}
use core::ops::ControlFlow;
use negu_bytecode::VerifiedModule;
use negu_runtime::Value;

/// Vista del marco activo antes de ejecutar la instrucción en `pc`.
pub struct DebugFrame<'a> {
    pub(crate) heap: &'a negu_gc::Heap,
    pub(crate) source_map: Option<&'a SourceMap>,
    pub(crate) locals_info: Option<&'a [LocalVarSpan]>,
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
        let span = self.visible().find(|s| s.name == name)?;
        self.local(span.reg)
    }
    pub fn locals(&self) -> Vec<(&'a str, Value)> {
        let mut seen = alloc::collections::BTreeSet::new();
        self.visible()
            .filter(|s| seen.insert(s.name.as_str()))
            .filter_map(|s| Some((s.name.as_str(), self.local(s.reg)?)))
            .collect()
    }
    fn visible(&self) -> impl Iterator<Item = &'a LocalVarSpan> {
        // El emisor cierra primero el ámbito más interno.
        let pc = self.pc;
        self.locals_info
            .unwrap_or_default()
            .iter()
            .filter(move |s| (s.start_pc as usize..s.end_pc as usize).contains(&pc))
    }

    /// Línea y columna de la sentencia, si el productor conservó la sección DEBUG.
    pub fn location(&self) -> Option<(u32, u32)> {
        self.module
            .lookup_location(self.function, u32::try_from(self.pc).ok()?)
    }
}

pub(crate) type DebugHook = dyn FnMut(DebugFrame<'_>) -> ControlFlow<()>;
