//! Operaciones base de `String` (`ADR-0008`, `ADR-0010`).

extern crate alloc;

use alloc::vec::Vec;
use negu_gc::{GcError, Heap, TraceRoots};
use negu_runtime::{JsErrorKind, JsString, StringHandle};

use crate::BuiltinError;

pub fn char_code_at(
    heap: &Heap,
    s: StringHandle,
    index: usize,
) -> Result<Option<u16>, BuiltinError> {
    Ok(heap.get_string(s)?.char_code_at(index))
}

pub fn slice(
    heap: &mut Heap,
    s: StringHandle,
    start: usize,
    end: usize,
    roots: &dyn TraceRoots,
) -> Result<StringHandle, BuiltinError> {
    let sub = heap.flatten_string(s)?.slice_utf16(start, end);
    Ok(heap.alloc_string(sub, roots)?)
}

pub fn index_of(
    heap: &mut Heap,
    haystack: StringHandle,
    needle: StringHandle,
    from: usize,
) -> Result<i32, BuiltinError> {
    heap.flatten_string(haystack)?;
    heap.flatten_string(needle)?;
    let h = heap.get_string(haystack)?;
    let n = heap.get_string(needle)?;
    Ok(h.index_of(&n, from).map(|i| i as i32).unwrap_or(-1))
}

pub fn repeat(
    heap: &mut Heap,
    s: StringHandle,
    count: usize,
    budget: &mut usize,
    roots: &dyn TraceRoots,
) -> Result<StringHandle, BuiltinError> {
    if count > *budget {
        return Err(BuiltinError::BudgetExceeded);
    }
    *budget -= count;
    let heap_limit = heap.config().heap_limit_bytes;
    let src = heap.flatten_string(s)?;
    let unit_bytes = src.byte_len();
    let total_bytes = unit_bytes.checked_mul(count).ok_or(BuiltinError::Throw(
        JsErrorKind::RangeError,
        "string demasiado grande",
    ))?;
    if total_bytes > heap_limit {
        return Err(BuiltinError::Gc(GcError::OutOfMemory));
    }
    if count == 1 {
        return Ok(s);
    }
    let out = match src {
        JsString::Latin1(bytes) => {
            let mut buf = Vec::new();
            buf.try_reserve(total_bytes)
                .map_err(|_| GcError::OutOfMemory)?;
            for _ in 0..count {
                buf.extend_from_slice(bytes);
            }
            JsString::Latin1(buf)
        }
        JsString::Utf16(units) => {
            let total_units = units.len().checked_mul(count).ok_or(GcError::OutOfMemory)?;
            let mut buf = Vec::new();
            buf.try_reserve(total_units)
                .map_err(|_| GcError::OutOfMemory)?;
            for _ in 0..count {
                buf.extend_from_slice(units);
            }
            JsString::Utf16(buf)
        }
    };
    Ok(heap.alloc_string(out, roots)?)
}

#[inline]
fn is_js_whitespace(u: u16) -> bool {
    matches!(
        u,
        0x0009..=0x000D
            | 0x0020
            | 0x00A0
            | 0x1680
            | 0x2000..=0x200A
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    )
}

pub fn trim(
    heap: &mut Heap,
    s: StringHandle,
    roots: &dyn TraceRoots,
) -> Result<StringHandle, BuiltinError> {
    let out = match heap.flatten_string(s)? {
        JsString::Latin1(bytes) => {
            let mut start = 0usize;
            let mut end = bytes.len();
            while start < end && is_js_whitespace(u16::from(bytes[start])) {
                start += 1;
            }
            while end > start && is_js_whitespace(u16::from(bytes[end - 1])) {
                end -= 1;
            }
            if start == 0 && end == bytes.len() {
                return Ok(s);
            }
            JsString::Latin1(bytes[start..end].to_vec())
        }
        JsString::Utf16(units) => {
            let mut start = 0usize;
            let mut end = units.len();
            while start < end && is_js_whitespace(units[start]) {
                start += 1;
            }
            while end > start && is_js_whitespace(units[end - 1]) {
                end -= 1;
            }
            if start == 0 && end == units.len() {
                return Ok(s);
            }
            JsString::Utf16(units[start..end].to_vec())
        }
    };
    Ok(heap.alloc_string(out, roots)?)
}

/// Codificación porcentual `encodeURI` / `encodeURIComponent` (`#![no_std]`).
pub fn encode_uri(input: &str, component: bool) -> alloc::string::String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = alloc::string::String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let unescaped = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            )
            || (!component
                && matches!(
                    b,
                    b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'
                ));
        if unescaped {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

/// Avanza un punto de código Unicode sobre UTF-16 preservando sustitutos aislados.
#[inline]
pub fn next_utf16_codepoint(units: &[u16], idx: usize) -> Option<(&[u16], usize)> {
    let first = *units.get(idx)?;
    if (0xD800..=0xDBFF).contains(&first)
        && let Some(&second) = units.get(idx + 1)
        && (0xDC00..=0xDFFF).contains(&second)
    {
        Some((&units[idx..idx + 2], idx + 2))
    } else {
        Some((&units[idx..idx + 1], idx + 1))
    }
}

/// Calcula el rango `(start, end)` de `String.prototype.substr` (ECMA-262 Annex B §B.2.2.1).
pub fn substr_range(len: usize, start: f64, length: Option<f64>) -> (usize, usize) {
    let size = len as f64;
    let mut s = if start.is_nan() || start == 0.0 {
        0.0
    } else if start == f64::INFINITY {
        size
    } else if start == f64::NEG_INFINITY {
        0.0
    } else {
        crate::math::trunc(start)
    };
    if s < 0.0 {
        s = (size + s).max(0.0);
    }
    let s_usize = s.min(size) as usize;
    let int_len = match length {
        None => size,
        Some(l) if l.is_nan() || l <= 0.0 => 0.0,
        Some(l) if l == f64::INFINITY => size,
        Some(l) => crate::math::trunc(l),
    };
    let rem = len.saturating_sub(s_usize);
    let take = (int_len.min(rem as f64)) as usize;
    (s_usize, s_usize + take)
}

/// Decodificación porcentual `decodeURI` / `decodeURIComponent` (`#![no_std]`).
pub fn decode_uri(input: &str, component: bool) -> Result<alloc::string::String, BuiltinError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    let hex_val = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(BuiltinError::Throw(
                    JsErrorKind::Error,
                    "URIError: secuencia porcentual incompleta",
                ));
            }
            let hi = hex_val(bytes[i + 1]).ok_or(BuiltinError::Throw(
                JsErrorKind::Error,
                "URIError: carácter hexadecimal inválido",
            ))?;
            let lo = hex_val(bytes[i + 2]).ok_or(BuiltinError::Throw(
                JsErrorKind::Error,
                "URIError: carácter hexadecimal inválido",
            ))?;
            let decoded = (hi << 4) | lo;
            if !component
                && matches!(
                    decoded,
                    b';' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b',' | b'#'
                )
            {
                out.extend_from_slice(&bytes[i..i + 3]);
            } else {
                out.push(decoded);
            }
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    alloc::string::String::from_utf8(out)
        .map_err(|_| BuiltinError::Throw(JsErrorKind::Error, "URIError: secuencia UTF-8 inválida"))
}
