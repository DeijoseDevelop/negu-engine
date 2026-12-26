//! Operaciones base de `Object` (`ADR-0010`).

extern crate alloc;

use alloc::vec::Vec;
use negu_gc::{CombinedRoots, Heap, TraceRoots};
use negu_runtime::{AtomId, AtomTable, JsErrorKind, ObjectHandle, PropertyAttrs, Value};

use crate::{BuiltinError, Intrinsics};

#[inline]
pub fn is(a: Value, b: Value) -> bool {
    a.same_value(b)
}

pub fn create(
    heap: &mut Heap,
    _intrinsics: &Intrinsics,
    proto: Option<ObjectHandle>,
    roots: &dyn TraceRoots,
) -> Result<ObjectHandle, BuiltinError> {
    Ok(heap.alloc_ordinary(proto, roots)?)
}

pub fn has_own(heap: &Heap, obj: ObjectHandle, key: AtomId) -> Result<bool, BuiltinError> {
    Ok(heap.has_own_property(obj, key)?)
}

pub fn keys(
    heap: &mut Heap,
    atoms: &AtomTable,
    intrinsics: &Intrinsics,
    obj: ObjectHandle,
    roots: &dyn TraceRoots,
) -> Result<ObjectHandle, BuiltinError> {
    let key_atoms = heap.own_enumerable_keys(obj, atoms)?;
    let arr = heap.alloc_array(Some(intrinsics.array_proto), roots)?;
    for atom in key_atoms {
        if atoms.is_symbol_atom(atom) || atoms.is_private_atom(atom) {
            continue;
        }
        let s = atoms.get(atom).cloned().ok_or(BuiltinError::Throw(
            JsErrorKind::TypeError,
            "átomo inválido",
        ))?;
        let p1 = [Value::from_object(arr)];
        let sh = heap.alloc_string(
            s,
            &CombinedRoots {
                outer: roots,
                local: &p1,
            },
        )?;
        let p2 = [Value::from_object(arr), Value::from_string(sh)];
        heap.array_push(
            arr,
            Value::from_string(sh),
            &CombinedRoots {
                outer: roots,
                local: &p2,
            },
        )?;
    }
    Ok(arr)
}

pub fn values(
    heap: &mut Heap,
    atoms: &AtomTable,
    intrinsics: &Intrinsics,
    obj: ObjectHandle,
    roots: &dyn TraceRoots,
) -> Result<ObjectHandle, BuiltinError> {
    let key_atoms = heap.own_enumerable_keys(obj, atoms)?;
    let mut vals = Vec::new();
    for atom in key_atoms {
        if atoms.is_symbol_atom(atom) || atoms.is_private_atom(atom) {
            continue;
        }
        vals.push(
            heap.get_own_property(obj, atom)?
                .unwrap_or(Value::UNDEFINED),
        );
    }
    let arr = heap.alloc_array(
        Some(intrinsics.array_proto),
        &CombinedRoots {
            outer: roots,
            local: &vals,
        },
    )?;
    let mut pinned = Vec::with_capacity(vals.len() + 1);
    pinned.push(Value::from_object(arr));
    pinned.extend_from_slice(&vals);
    for val in vals {
        heap.array_push(
            arr,
            val,
            &CombinedRoots {
                outer: roots,
                local: &pinned,
            },
        )?;
    }
    Ok(arr)
}

pub fn assign(
    atoms: &AtomTable,
    heap: &mut Heap,
    target: ObjectHandle,
    source: ObjectHandle,
    roots: &dyn TraceRoots,
) -> Result<ObjectHandle, BuiltinError> {
    let pairs: Vec<(AtomId, Value)> = heap
        .own_enumerable_keys(source, atoms)?
        .into_iter()
        .filter_map(|atom| {
            heap.get_own_property(source, atom)
                .ok()
                .flatten()
                .map(|v| (atom, v))
        })
        .collect();
    let mut pinned = Vec::with_capacity(pairs.len() + 2);
    pinned.push(Value::from_object(target));
    pinned.push(Value::from_object(source));
    for &(_, val) in &pairs {
        pinned.push(val);
    }
    for (atom, val) in pairs {
        heap.set_property(
            target,
            atom,
            val,
            &CombinedRoots {
                outer: roots,
                local: &pinned,
            },
        )?;
    }
    Ok(target)
}

pub fn define_property(
    heap: &mut Heap,
    obj: ObjectHandle,
    key: AtomId,
    value: Value,
    attrs: PropertyAttrs,
    roots: &dyn TraceRoots,
) -> Result<(), BuiltinError> {
    heap.set_property_attrs(obj, key, value, attrs, roots)?;
    Ok(())
}

pub fn get_prototype_of(
    heap: &Heap,
    obj: ObjectHandle,
) -> Result<Option<ObjectHandle>, BuiltinError> {
    Ok(heap.get_prototype(obj)?)
}

pub fn set_prototype_of(
    heap: &mut Heap,
    obj: ObjectHandle,
    proto: Option<ObjectHandle>,
) -> Result<(), BuiltinError> {
    heap.set_prototype(obj, proto)?;
    Ok(())
}
