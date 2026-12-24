//! Operaciones base de `Number` (`ADR-0010`).

extern crate alloc;

use alloc::string::String;
use negu_runtime::{Value, format_number_js};

pub const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
pub const MIN_SAFE_INTEGER: f64 = -9_007_199_254_740_991.0;
pub const EPSILON: f64 = f64::EPSILON;

#[inline]
pub fn is_nan(v: Value) -> bool {
    v.is_nan()
}

#[inline]
pub fn is_finite(v: Value) -> bool {
    v.as_number().is_some_and(f64::is_finite)
}

#[inline]
pub fn is_integer(v: Value) -> bool {
    v.as_number()
        .is_some_and(|n| n.is_finite() && crate::math::trunc(n) == n)
}

#[inline]
pub fn is_safe_integer(v: Value) -> bool {
    v.as_number()
        .is_some_and(|n| n.is_finite() && crate::math::trunc(n) == n && n.abs() <= MAX_SAFE_INTEGER)
}

#[inline]
pub fn to_string(v: Value) -> Option<String> {
    v.as_number().map(format_number_js)
}
