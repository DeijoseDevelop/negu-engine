//! Constructores base de `Error` (`ADR-0010`).

use negu_gc::{CombinedRoots, Heap, TraceRoots};
use negu_runtime::{AtomTable, JsErrorKind, ObjectHandle, PropertyAttrs, Value, atom::well_known};

use crate::{BuiltinError, Intrinsics};

pub fn create(
    heap: &mut Heap,
    atoms: &AtomTable,
    intrinsics: &Intrinsics,
    kind: JsErrorKind,
    message: &str,
    roots: &dyn TraceRoots,
) -> Result<ObjectHandle, BuiltinError> {
    let proto = match kind {
        JsErrorKind::TypeError => intrinsics.type_error_proto,
        JsErrorKind::RangeError => intrinsics.range_error_proto,
        JsErrorKind::SyntaxError => intrinsics.syntax_error_proto,
        JsErrorKind::ReferenceError => intrinsics.reference_error_proto,
        JsErrorKind::EvalError => intrinsics
            .modern()
            .map(|m| m.eval_error_proto)
            .unwrap_or(intrinsics.error_proto),
        JsErrorKind::URIError => intrinsics
            .modern()
            .map(|m| m.uri_error_proto)
            .unwrap_or(intrinsics.error_proto),
        JsErrorKind::Error => intrinsics.error_proto,
    };
    let msg_handle = heap.alloc_str(message, roots)?;
    let pinned1 = [Value::from_string(msg_handle)];
    let obj = heap.alloc_error(
        Some(proto),
        kind,
        msg_handle,
        &CombinedRoots {
            outer: roots,
            local: &pinned1,
        },
    )?;
    let pinned2 = [Value::from_string(msg_handle), Value::from_object(obj)];
    let name_handle = heap.alloc_str(
        kind.as_str(),
        &CombinedRoots {
            outer: roots,
            local: &pinned2,
        },
    )?;
    let pinned3 = [
        Value::from_string(msg_handle),
        Value::from_object(obj),
        Value::from_string(name_handle),
    ];
    let r3 = CombinedRoots {
        outer: roots,
        local: &pinned3,
    };
    heap.set_property_attrs(
        obj,
        well_known::NAME,
        Value::from_string(name_handle),
        PropertyAttrs::NON_ENUM,
        &r3,
    )?;
    heap.set_property_attrs(
        obj,
        well_known::MESSAGE,
        Value::from_string(msg_handle),
        PropertyAttrs::NON_ENUM,
        &r3,
    )?;
    let _ = atoms;
    Ok(obj)
}
