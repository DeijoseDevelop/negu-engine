//! Semántica de coerciones, comparaciones y `typeof` ECMAScript (`no_std`).

extern crate alloc;

use alloc::string::{String, ToString};
use negu_gc::{Heap, ObjectKind, TraceRoots};
use negu_runtime::{StringHandle, Value, format_number_js};

use crate::context::VmError;

pub fn to_boolean(heap: &Heap, v: Value) -> bool {
    if let Some(sh) = v.as_string() {
        return heap.string_len(sh).is_ok_and(|l| l > 0);
    }
    if v.is_object() {
        return true;
    }
    v.to_bool_primitive().unwrap_or(false)
}

pub fn to_number(heap: &Heap, v: Value) -> f64 {
    if let Some(n) = v.as_number() {
        return n;
    }
    if v.is_undefined() {
        return f64::NAN;
    }
    if v.is_null() || v.as_bool() == Some(false) {
        return 0.0;
    }
    if v.as_bool() == Some(true) {
        return 1.0;
    }
    if let Some(sh) = v.as_string()
        && let Ok(s) = heap.get_string(sh)
    {
        let text = s.to_utf8_lossy();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return 0.0;
        }
        return match trimmed {
            "Infinity" | "+Infinity" => f64::INFINITY,
            "-Infinity" => f64::NEG_INFINITY,
            _ => trimmed.parse::<f64>().unwrap_or(f64::NAN),
        };
    }
    f64::NAN
}

pub fn to_string_lossy(heap: &Heap, v: Value) -> String {
    if v.is_undefined() {
        return String::from("undefined");
    }
    if v.is_null() {
        return String::from("null");
    }
    if let Some(b) = v.as_bool() {
        return String::from(if b { "true" } else { "false" });
    }
    if let Some(n) = v.as_number() {
        return format_number_js(n);
    }
    if let Some(sh) = v.as_string()
        && let Ok(s) = heap.get_string(sh)
    {
        return s.to_utf8_lossy();
    }
    if let Some(oh) = v.as_object()
        && let Ok(obj) = heap.get_object(oh)
    {
        return match &obj.kind {
            ObjectKind::Array(arr) => {
                let mut out = String::new();
                for i in 0..arr.len() {
                    if i > 0 {
                        out.push(',');
                    }
                    let el = arr.get(i);
                    if !el.is_undefined() && !el.is_null() && !el.is_hole() {
                        out.push_str(&to_string_lossy(heap, el));
                    }
                }
                out
            }
            ObjectKind::Function(_) | ObjectKind::BoundFunction { .. } => {
                String::from("[Function]")
            }
            ObjectKind::PrimitiveWrapper(prim) => to_string_lossy(heap, *prim),
            ObjectKind::Error(e) => {
                let msg = heap
                    .get_string(e.message)
                    .map(|s| s.to_utf8_lossy())
                    .unwrap_or_default();
                if msg.is_empty() {
                    e.kind.as_str().to_string()
                } else {
                    let mut s = e.kind.as_str().to_string();
                    s.push_str(": ");
                    s.push_str(&msg);
                    s
                }
            }
            _ => String::from("[object Object]"),
        };
    }
    String::from("undefined")
}

pub fn to_js_string(
    heap: &mut Heap,
    v: Value,
    roots: &dyn TraceRoots,
) -> Result<StringHandle, VmError> {
    if let Some(sh) = v.as_string() {
        return Ok(sh);
    }
    let text = to_string_lossy(heap, v);
    Ok(heap.alloc_str(&text, roots)?)
}

pub fn typeof_str(heap: &Heap, v: Value) -> &'static str {
    if v.is_undefined() {
        "undefined"
    } else if v.is_null() {
        "object"
    } else if v.is_bool() {
        "boolean"
    } else if v.is_number() {
        "number"
    } else if v.is_string() {
        "string"
    } else if v.is_symbol() {
        "symbol"
    } else if let Some(oh) = v.as_object() {
        match heap.get_object(oh).map(|o| &o.kind) {
            Ok(ObjectKind::Function(_) | ObjectKind::BoundFunction { .. }) => "function",
            _ => "object",
        }
    } else {
        "undefined"
    }
}

pub fn strict_eq(heap: &Heap, a: Value, b: Value) -> Result<bool, VmError> {
    if let (Some(sa), Some(sb)) = (a.as_string(), b.as_string()) {
        return Ok(heap.get_string(sa)? == heap.get_string(sb)?);
    }
    Ok(a.strict_eq(b))
}

pub fn abstract_eq(heap: &Heap, a: Value, b: Value) -> Result<bool, VmError> {
    if (a.is_null() && b.is_undefined()) || (a.is_undefined() && b.is_null()) {
        return Ok(true);
    }
    if a.is_number() && b.is_number() {
        return Ok(a.strict_eq(b));
    }
    if a.is_string() && b.is_string() {
        return strict_eq(heap, a, b);
    }
    if a.is_bool() {
        let an = Value::from_f64(if a.as_bool() == Some(true) { 1.0 } else { 0.0 });
        return abstract_eq(heap, an, b);
    }
    if b.is_bool() {
        let bn = Value::from_f64(if b.as_bool() == Some(true) { 1.0 } else { 0.0 });
        return abstract_eq(heap, a, bn);
    }
    if (a.is_number() && b.is_string()) || (a.is_string() && b.is_number()) {
        let an = to_number(heap, a);
        let bn = to_number(heap, b);
        return Ok(an == bn);
    }
    Ok(a.strict_eq(b))
}
