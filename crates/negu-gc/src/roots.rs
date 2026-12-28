//! Raíces precisas (`RootStack` / `Tracer`) para el GC Mark-and-Sweep.

extern crate alloc;

use alloc::vec::Vec;
use negu_runtime::{BigIntHandle, ObjectHandle, StringHandle, Value};

/// Marca de alcance sobre `RootStack` para proteger temporales a través de
/// puntos de asignación sin requerir `unsafe` ni lifetimes complejos.
#[derive(Clone, Copy, Debug)]
pub struct RootScope(usize);

/// Pila precisa de raíces gestionada por cada instancia del runtime.
#[derive(Debug, Default)]
pub struct RootStack {
    values: Vec<Value>,
}

impl RootStack {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn push(&mut self, value: Value) {
        self.values.push(value);
    }

    #[inline]
    pub fn pop(&mut self) -> Option<Value> {
        self.values.pop()
    }

    #[inline]
    pub fn open_scope(&self) -> RootScope {
        RootScope(self.values.len())
    }

    #[inline]
    pub fn close_scope(&mut self, scope: RootScope) {
        self.values.truncate(scope.0);
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    #[inline]
    pub fn as_slice(&self) -> &[Value] {
        &self.values
    }
}

/// Contrato implementado por la VM y los contenedores de `Intrinsics` para
/// exponer todas sus referencias vivas al recolector sin acoplar `negu-gc` a
/// capas superiores.
pub trait TraceRoots {
    fn trace(&self, tracer: &mut Tracer<'_>);
}

impl TraceRoots for RootStack {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        for &v in &self.values {
            tracer.mark_value(v);
        }
    }
}

impl TraceRoots for () {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}
}

/// Compone un trazador externo con temporales vivos en la pila de Rust.
pub struct CombinedRoots<'a> {
    pub outer: &'a dyn TraceRoots,
    pub local: &'a [Value],
}

impl TraceRoots for CombinedRoots<'_> {
    #[inline]
    fn trace(&self, tracer: &mut Tracer<'_>) {
        self.outer.trace(tracer);
        for &v in self.local {
            tracer.mark_value(v);
        }
    }
}

#[inline]
pub(crate) fn bitset_get(words: &[u64], idx: usize) -> bool {
    words
        .get(idx >> 6)
        .is_some_and(|w| (w & (1u64 << (idx & 63))) != 0)
}

#[inline]
pub(crate) fn bitset_set(words: &mut [u64], idx: usize) -> bool {
    if let Some(word) = words.get_mut(idx >> 6) {
        let mask = 1u64 << (idx & 63);
        let was_set = (*word & mask) != 0;
        *word |= mask;
        !was_set
    } else {
        false
    }
}

/// Marcador iterativo que alimenta las worklists de objetos y strings del GC.
pub struct Tracer<'a> {
    pub(crate) obj_worklist: &'a mut Vec<ObjectHandle>,
    pub(crate) str_worklist: &'a mut Vec<StringHandle>,
    pub(crate) obj_marks: &'a mut [u64],
    pub(crate) str_marks: &'a mut [u64],
    pub(crate) bigint_marks: &'a mut [u64],
}

impl<'a> Tracer<'a> {
    #[inline]
    pub fn mark_value(&mut self, value: Value) {
        // Todos los valores primitivos no gestionados (f64, imm, int32) viven por debajo de TAG_OBJECT.
        if value.raw_bits() < 0xfffa_0000_0000_0000 {
            return;
        }
        if let Some(h) = value.as_object() {
            self.mark_object(h);
        } else if let Some(s) = value.as_string() {
            self.mark_string(s);
        } else if let Some(b) = value.as_bigint() {
            self.mark_bigint(b);
        }
    }

    #[inline]
    pub fn mark_bigint(&mut self, handle: BigIntHandle) {
        let _ = bitset_set(self.bigint_marks, handle.0 as usize);
    }

    #[inline]
    pub fn mark_object(&mut self, handle: ObjectHandle) {
        if bitset_set(self.obj_marks, handle.0 as usize) {
            self.obj_worklist.push(handle);
        }
    }

    #[inline]
    pub fn mark_string(&mut self, handle: StringHandle) {
        if bitset_set(self.str_marks, handle.0 as usize) {
            self.str_worklist.push(handle);
        }
    }
}
