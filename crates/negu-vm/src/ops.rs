//! Semántica de coerciones, comparaciones y `typeof` ECMAScript (`no_std`).

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use negu_gc::{Heap, ObjectKind, TraceRoots};
use negu_runtime::{ObjectHandle, StringHandle, Value, format_number_js};

use crate::context::VmError;

pub fn to_boolean(heap: &Heap, v: Value) -> bool {
    if let Some(sh) = v.as_string() {
        return heap.string_len(sh).is_ok_and(|l| l > 0);
    }
    if let Some(bh) = v.as_bigint() {
        return heap.get_bigint(bh).is_ok_and(|b| !b.is_zero());
    }
    if v.is_symbol() || v.is_object() {
        return true;
    }
    v.to_bool_primitive().unwrap_or(false)
}

fn is_js_ws(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\r' | ' ' | '\u{000B}' | '\u{000C}' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// Convierte un string a número según ECMA-262 `StringToNumber` (`#![no_std]`).
pub fn parse_js_string_number(raw: &str) -> f64 {
    let trimmed = raw.trim_matches(is_js_ws);
    if trimmed.is_empty() {
        return 0.0;
    }
    match trimmed {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'0' {
        let radix = match bytes[1] {
            b'x' | b'X' => Some(16u32),
            b'b' | b'B' => Some(2u32),
            b'o' | b'O' => Some(8u32),
            _ => None,
        };
        if let Some(r) = radix {
            let digits = &bytes[2..];
            if digits.is_empty() {
                return f64::NAN;
            }
            let mut acc = 0.0f64;
            let rf = r as f64;
            for &b in digits {
                let d = match b {
                    b'0'..=b'9' => (b - b'0') as u32,
                    b'a'..=b'f' => (b - b'a' + 10) as u32,
                    b'A'..=b'F' => (b - b'A' + 10) as u32,
                    _ => return f64::NAN,
                };
                if d >= r {
                    return f64::NAN;
                }
                acc = acc * rf + d as f64;
            }
            return acc;
        }
    }
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut has_digits = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        has_digits = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            has_digits = true;
            i += 1;
        }
    }
    if !has_digits {
        return f64::NAN;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            return f64::NAN;
        }
    }
    if i != bytes.len() {
        return f64::NAN;
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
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
        return parse_js_string_number(&s.to_utf8_lossy());
    }
    f64::NAN
}

pub fn to_string_lossy(heap: &Heap, v: Value) -> String {
    let mut visited = Vec::new();
    to_string_lossy_inner(heap, v, &mut visited, 0)
}

fn to_string_lossy_inner(
    heap: &Heap,
    v: Value,
    visited: &mut Vec<ObjectHandle>,
    depth: usize,
) -> String {
    if depth >= 64 {
        return String::new();
    }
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
    if let Some(bh) = v.as_bigint()
        && let Ok(b) = heap.get_bigint(bh)
    {
        return b.to_string_radix(10);
    }
    if v.is_symbol() {
        return String::from("Symbol()");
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
                if visited.contains(&oh) {
                    return String::new();
                }
                visited.push(oh);
                let mut out = String::new();
                for i in 0..arr.len() {
                    if i > 0 {
                        out.push(',');
                    }
                    let el = arr.get(i);
                    if !el.is_undefined() && !el.is_null() && !el.is_hole() {
                        out.push_str(&to_string_lossy_inner(heap, el, visited, depth + 1));
                    }
                }
                visited.pop();
                out
            }
            ObjectKind::Function(_) | ObjectKind::BoundFunction(_) => String::from("[Function]"),
            ObjectKind::HostObject(h) if h.callable => String::from("[Function]"),
            ObjectKind::PrimitiveWrapper(prim) => {
                if visited.contains(&oh) {
                    return String::new();
                }
                visited.push(oh);
                let s = to_string_lossy_inner(heap, *prim, visited, depth + 1);
                visited.pop();
                s
            }
            ObjectKind::RegExp(re) => {
                let p = heap
                    .get_string(re.pattern)
                    .map(|s| s.to_utf8_lossy())
                    .unwrap_or_default();
                let f = heap
                    .get_string(re.flags)
                    .map(|s| s.to_utf8_lossy())
                    .unwrap_or_default();
                let mut s = String::from("/");
                s.push_str(&p);
                s.push('/');
                s.push_str(&f);
                s
            }
            ObjectKind::Map(_) => String::from("[object Map]"),
            ObjectKind::Set(_) => String::from("[object Set]"),
            ObjectKind::WeakMap(_) => String::from("[object WeakMap]"),
            ObjectKind::WeakSet(_) => String::from("[object WeakSet]"),
            ObjectKind::ArrayBuffer(_) => String::from("[object ArrayBuffer]"),
            ObjectKind::DataView(_) => String::from("[object DataView]"),
            ObjectKind::Promise(_) => String::from("[object Promise]"),
            ObjectKind::Generator(_) => String::from("[object Generator]"),
            ObjectKind::TypedArray(ta) => {
                let mut s = String::from("[object ");
                s.push_str(ta.kind.name());
                s.push(']');
                s
            }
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
    } else if v.is_bigint() {
        "bigint"
    } else if let Some(oh) = v.as_object() {
        match heap.get_object(oh).map(|o| &o.kind) {
            Ok(ObjectKind::Function(_) | ObjectKind::BoundFunction(_)) => "function",
            Ok(ObjectKind::HostObject(h)) if h.callable => "function",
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
    if let (Some(ba), Some(bb)) = (a.as_bigint(), b.as_bigint()) {
        return Ok(heap.get_bigint(ba)? == heap.get_bigint(bb)?);
    }
    Ok(a.strict_eq(b))
}

pub fn same_value_zero(heap: &Heap, a: Value, b: Value) -> Result<bool, VmError> {
    if let (Some(na), Some(nb)) = (a.as_number(), b.as_number()) {
        if na.is_nan() && nb.is_nan() {
            return Ok(true);
        }
        return Ok(na == nb);
    }
    strict_eq(heap, a, b)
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
    if a.is_bigint() && b.is_bigint() {
        return strict_eq(heap, a, b);
    }
    if let (Some(ba), Some(nb)) = (a.as_bigint(), b.as_number()) {
        return Ok(cmp_bigint_f64(heap.get_bigint(ba)?, nb) == Some(core::cmp::Ordering::Equal));
    }
    if let (Some(na), Some(bb)) = (a.as_number(), b.as_bigint()) {
        return Ok(cmp_bigint_f64(heap.get_bigint(bb)?, na) == Some(core::cmp::Ordering::Equal));
    }
    if let (Some(ba), Some(sb)) = (a.as_bigint(), b.as_string()) {
        let raw = heap.get_string(sb)?.to_utf8_lossy();
        let trimmed = raw.trim();
        return if trimmed.is_empty() {
            Ok(heap.get_bigint(ba)?.is_zero())
        } else if let Some(parsed) = negu_runtime::JsBigInt::parse_str(trimmed) {
            Ok(heap.get_bigint(ba)? == &parsed)
        } else {
            Ok(false)
        };
    }
    if a.is_string() && b.is_bigint() {
        return abstract_eq(heap, b, a);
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

pub fn cmp_bigint_f64(bi: &negu_runtime::JsBigInt, n: f64) -> Option<core::cmp::Ordering> {
    use core::cmp::Ordering;
    if n.is_nan() {
        return None;
    }
    if n.is_infinite() {
        return Some(if n.is_sign_positive() {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    let trunc = negu_builtins::math::trunc(n);
    let bi_neg = bi.is_negative();
    let n_neg = trunc < 0.0;
    if bi_neg != n_neg && !(bi.is_zero() && trunc == 0.0) {
        return Some(if bi_neg {
            Ordering::Less
        } else {
            Ordering::Greater
        });
    }
    // Comparación exacta mediante representación entera decimal/potencia.
    let n_abs = if n_neg { -trunc } else { trunc };
    let n_bi = f64_int_to_bigint(n_abs);
    let ord = if bi_neg {
        n_bi.cmp_val(bi)
    } else {
        bi.cmp_val(&n_bi)
    };
    if trunc == n {
        Some(ord)
    } else if ord == Ordering::Equal {
        Some(if n > trunc {
            Ordering::Less
        } else {
            Ordering::Greater
        })
    } else {
        Some(ord)
    }
}

fn f64_int_to_bigint(abs_trunc: f64) -> negu_runtime::JsBigInt {
    if abs_trunc == 0.0 {
        return negu_runtime::JsBigInt::zero();
    }
    let bits = abs_trunc.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i32 - 1023;
    let mant = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    let base = negu_runtime::JsBigInt::from_u64(mant);
    if exp >= 52 {
        base.shl((exp - 52) as u32).unwrap_or(base)
    } else if exp >= 0 {
        base.shr((52 - exp) as u32)
    } else {
        negu_runtime::JsBigInt::zero()
    }
}
