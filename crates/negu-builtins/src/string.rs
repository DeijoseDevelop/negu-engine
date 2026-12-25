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
    let sub = heap.get_string(s)?.slice_utf16(start, end);
    Ok(heap.alloc_string(sub, roots)?)
}

pub fn index_of(
    heap: &Heap,
    haystack: StringHandle,
    needle: StringHandle,
    from: usize,
) -> Result<i32, BuiltinError> {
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
    let src = heap.get_string(s)?.into_owned();
    let unit_bytes = src.byte_len();
    let total_bytes = unit_bytes.checked_mul(count).ok_or(BuiltinError::Throw(
        JsErrorKind::RangeError,
        "string demasiado grande",
    ))?;
    if total_bytes > heap.config().heap_limit_bytes {
        return Err(BuiltinError::Gc(GcError::OutOfMemory));
    }
    let out = match src {
        JsString::Latin1(bytes) => {
            let mut buf = Vec::new();
            buf.try_reserve(total_bytes)
                .map_err(|_| GcError::OutOfMemory)?;
            for _ in 0..count {
                buf.extend_from_slice(&bytes);
            }
            JsString::Latin1(buf)
        }
        JsString::Utf16(units) => {
            let total_units = units.len().checked_mul(count).ok_or(GcError::OutOfMemory)?;
            let mut buf = Vec::new();
            buf.try_reserve(total_units)
                .map_err(|_| GcError::OutOfMemory)?;
            for _ in 0..count {
                buf.extend_from_slice(&units);
            }
            JsString::Utf16(buf)
        }
    };
    Ok(heap.alloc_string(out, roots)?)
}

pub fn trim(
    heap: &mut Heap,
    s: StringHandle,
    roots: &dyn TraceRoots,
) -> Result<StringHandle, BuiltinError> {
    let text = heap.get_string(s)?.to_utf8_lossy();
    let trimmed = text.trim().trim_matches('\u{feff}');
    Ok(heap.alloc_str(trimmed, roots)?)
}
