//! Operaciones base de `Array` (`ADR-0010`).

extern crate alloc;

use alloc::vec::Vec;
use negu_gc::{ArrayStorage, CombinedRoots, GcError, Heap, ObjectKind, TraceRoots};
use negu_runtime::{JsErrorKind, ObjectHandle, Value};

use crate::{BuiltinError, Intrinsics};

pub fn is_array(heap: &Heap, value: Value) -> bool {
    value
        .as_object()
        .and_then(|h| heap.get_object(h).ok())
        .is_some_and(|obj| matches!(obj.kind, ObjectKind::Array(_)))
}

pub fn push(
    heap: &mut Heap,
    arr: ObjectHandle,
    val: Value,
    roots: &dyn TraceRoots,
) -> Result<usize, BuiltinError> {
    Ok(heap.array_push(arr, val, roots)?)
}

pub fn pop(heap: &mut Heap, arr: ObjectHandle) -> Result<Value, BuiltinError> {
    Ok(heap.array_pop(arr)?)
}

pub fn slice(
    heap: &mut Heap,
    intrinsics: &Intrinsics,
    arr: ObjectHandle,
    start: usize,
    end: usize,
    roots: &dyn TraceRoots,
) -> Result<ObjectHandle, BuiltinError> {
    let len = heap.array_len(arr)?;
    let s = start.min(len);
    let e = end.min(len);
    let out = heap.alloc_array(
        Some(intrinsics.array_proto),
        &CombinedRoots {
            outer: roots,
            local: &[Value::from_object(arr)],
        },
    )?;
    if s < e {
        for i in s..e {
            let v = heap.array_get(arr, i)?;
            let pinned = [Value::from_object(arr), Value::from_object(out), v];
            heap.array_push(
                out,
                v,
                &CombinedRoots {
                    outer: roots,
                    local: &pinned,
                },
            )?;
        }
    }
    Ok(out)
}

pub fn index_of(
    heap: &Heap,
    arr: ObjectHandle,
    needle: Value,
    from: usize,
) -> Result<i32, BuiltinError> {
    let len = heap.array_len(arr)?;
    for i in from.min(len)..len {
        if heap.array_get(arr, i)?.strict_eq(needle) {
            return Ok(i as i32);
        }
    }
    Ok(-1)
}

/// Ordena un array usando un comparador dinámico (`&mut dyn FnMut`) para
/// evitar clonación por monomorfización (`ADR-0007`).
pub fn sort_with_comparator(
    heap: &mut Heap,
    arr: ObjectHandle,
    budget: &mut usize,
    cmp: &mut dyn FnMut(&mut Heap, Value, Value) -> Result<f64, BuiltinError>,
) -> Result<(), BuiltinError> {
    let mut vals: Vec<Value> = match &mut heap.get_object_mut(arr)?.kind {
        ObjectKind::Array(storage) => {
            let len = storage.len();
            let mut tmp = Vec::new();
            tmp.try_reserve(len).map_err(|_| GcError::OutOfMemory)?;
            for i in 0..len {
                tmp.push(storage.get(i));
            }
            **storage = ArrayStorage::empty();
            tmp
        }
        _ => {
            return Err(BuiltinError::Throw(
                JsErrorKind::TypeError,
                "el receptor no es un Array",
            ));
        }
    };

    let mut sort_err: Option<BuiltinError> = None;
    vals.sort_by(|&a, &b| {
        if sort_err.is_some() {
            return core::cmp::Ordering::Equal;
        }
        if *budget == 0 {
            sort_err = Some(BuiltinError::BudgetExceeded);
            return core::cmp::Ordering::Equal;
        }
        *budget -= 1;
        match cmp(heap, a, b) {
            Ok(d) if d < 0.0 => core::cmp::Ordering::Less,
            Ok(d) if d > 0.0 => core::cmp::Ordering::Greater,
            Ok(_) => core::cmp::Ordering::Equal,
            Err(e) => {
                sort_err = Some(e);
                core::cmp::Ordering::Equal
            }
        }
    });

    if let ObjectKind::Array(storage) = &mut heap.get_object_mut(arr)?.kind {
        **storage = ArrayStorage::Compact64(vals);
    }
    match sort_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
