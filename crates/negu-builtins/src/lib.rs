//! Builtins base de capa 1 (especificación v4.0 §15, `ADR-0010`):
//! `Object`, `Function`, `Array`, `String`, `Number`, `Math`, `Error` y `JSON`.
//!
//! No incluye `eval`/`new Function` (Fase 3) ni `Math.random` implícito (§20).
//! `#![no_std]` + `alloc`, cero dependencias externas y cero `unsafe`.
#![no_std]

extern crate alloc;

pub mod array;
pub mod error;
pub mod json;
pub mod math;
pub mod number;
pub mod object;
pub mod string;

use negu_gc::{GcError, Heap, TraceRoots, Tracer};
use negu_runtime::{AtomTable, JsErrorKind, ObjectHandle, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinError {
    Gc(GcError),
    Throw(JsErrorKind, &'static str),
    BudgetExceeded,
}

impl From<GcError> for BuiltinError {
    fn from(err: GcError) -> Self {
        Self::Gc(err)
    }
}

/// Handles raíz de todos los prototipos base de capa 1 (trazados por el GC).
#[derive(Clone, Copy, Debug)]
pub struct Intrinsics {
    pub object_proto: ObjectHandle,
    pub function_proto: ObjectHandle,
    pub array_proto: ObjectHandle,
    pub string_proto: ObjectHandle,
    pub number_proto: ObjectHandle,
    pub error_proto: ObjectHandle,
    pub type_error_proto: ObjectHandle,
    pub range_error_proto: ObjectHandle,
    pub syntax_error_proto: ObjectHandle,
    pub math_obj: ObjectHandle,
    pub json_obj: ObjectHandle,
}

impl TraceRoots for Intrinsics {
    fn trace(&self, tracer: &mut Tracer<'_>) {
        tracer.mark_object(self.object_proto);
        tracer.mark_object(self.function_proto);
        tracer.mark_object(self.array_proto);
        tracer.mark_object(self.string_proto);
        tracer.mark_object(self.number_proto);
        tracer.mark_object(self.error_proto);
        tracer.mark_object(self.type_error_proto);
        tracer.mark_object(self.range_error_proto);
        tracer.mark_object(self.syntax_error_proto);
        tracer.mark_object(self.math_obj);
        tracer.mark_object(self.json_obj);
    }
}

/// Inicializa la cadena de prototipos y objetos globales base de capa 1.
pub fn bootstrap(heap: &mut Heap, atoms: &mut AtomTable) -> Result<Intrinsics, GcError> {
    let empty_roots = ();
    let object_proto = heap.alloc_ordinary(None, &empty_roots)?;
    let function_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let array_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let string_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let number_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let error_proto = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let type_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let range_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let syntax_error_proto = heap.alloc_ordinary(Some(error_proto), &empty_roots)?;
    let math_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;
    let json_obj = heap.alloc_ordinary(Some(object_proto), &empty_roots)?;

    let intrinsics = Intrinsics {
        object_proto,
        function_proto,
        array_proto,
        string_proto,
        number_proto,
        error_proto,
        type_error_proto,
        range_error_proto,
        syntax_error_proto,
        math_obj,
        json_obj,
    };

    // Constantes estándar en `Math`.
    let constants = [
        ("E", core::f64::consts::E),
        ("PI", core::f64::consts::PI),
        ("SQRT2", core::f64::consts::SQRT_2),
        ("LN2", core::f64::consts::LN_2),
        ("LN10", core::f64::consts::LN_10),
    ];
    for (name, val) in constants {
        let atom = atoms.intern_str(name);
        heap.set_property_attrs(
            math_obj,
            atom,
            Value::from_f64(val),
            negu_runtime::PropertyAttrs::READONLY,
            &intrinsics,
        )?;
    }

    Ok(intrinsics)
}
