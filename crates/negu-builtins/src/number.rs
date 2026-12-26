//! Operaciones base de `Number` (`ADR-0010`).

extern crate alloc;

use alloc::string::String;
use negu_runtime::{Value, format_number_js};

pub const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
pub const MIN_SAFE_INTEGER: f64 = -9_007_199_254_740_991.0;
pub const MAX_VALUE: f64 = f64::MAX;
pub const MIN_VALUE: f64 = 5e-324;
pub const EPSILON: f64 = f64::EPSILON;

/// Implementación `parseInt(str, radix)` acorde a ECMA-262 `#![no_std]`.
pub fn parse_int(text: &str, radix_raw: f64) -> f64 {
    let mut s = text.trim();
    if s.is_empty() {
        return f64::NAN;
    }
    let mut sign = 1.0;
    if let Some(rest) = s.strip_prefix('-') {
        sign = -1.0;
        s = rest;
    } else if let Some(rest) = s.strip_prefix('+') {
        s = rest;
    }
    let mut radix = if radix_raw.is_nan() || radix_raw == 0.0 || !radix_raw.is_finite() {
        0i32
    } else {
        negu_runtime::to_int32_bits(radix_raw)
    };
    let mut strip_prefix = true;
    if radix != 0 {
        if !(2..=36).contains(&radix) {
            return f64::NAN;
        }
        if radix != 16 {
            strip_prefix = false;
        }
    } else {
        radix = 10;
    }
    if strip_prefix && (s.starts_with("0x") || s.starts_with("0X")) {
        radix = 16;
        s = &s[2..];
    }
    let mut found = false;
    let mut acc = 0.0f64;
    for ch in s.chars() {
        let d = match ch {
            '0'..='9' => (ch as i32) - ('0' as i32),
            'a'..='z' => (ch as i32) - ('a' as i32) + 10,
            'A'..='Z' => (ch as i32) - ('A' as i32) + 10,
            _ => break,
        };
        if d >= radix {
            break;
        }
        found = true;
        acc = acc * (radix as f64) + (d as f64);
    }
    if !found { f64::NAN } else { sign * acc }
}

/// Implementación `parseFloat(str)` acorde a ECMA-262 `#![no_std]`.
pub fn parse_float(text: &str) -> f64 {
    let s = text.trim();
    if s.is_empty() {
        return f64::NAN;
    }
    if s.starts_with("Infinity") || s.starts_with("+Infinity") {
        return f64::INFINITY;
    }
    if s.starts_with("-Infinity") {
        return f64::NEG_INFINITY;
    }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let mut has_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        has_digit = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            has_digit = true;
            i += 1;
        }
    }
    if !has_digit {
        return f64::NAN;
    }
    let mut end = i;
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            end = j;
        }
    }
    s[..end].parse::<f64>().unwrap_or(f64::NAN)
}

/// Formatea un número con `digits` decimales (`Number.prototype.toFixed`).
pub fn to_fixed(val: f64, digits: usize) -> String {
    if val.is_nan() {
        return String::from("NaN");
    }
    if val.is_infinite() {
        return String::from(if val.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        });
    }
    if val.abs() >= 1e21 {
        return format_number_js(val);
    }
    let out = alloc::format!("{val:.digits$}");
    if out == "-0" || out.starts_with("-0.") && out[3..].bytes().all(|b| b == b'0') {
        out[1..].into()
    } else {
        out
    }
}

/// Formatea en notación científica (`Number.prototype.toExponential`).
pub fn to_exponential(val: f64, digits: Option<usize>) -> String {
    if val.is_nan() {
        return String::from("NaN");
    }
    if val.is_infinite() {
        return String::from(if val.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        });
    }
    let neg = val.is_sign_negative() && val != 0.0;
    let abs = val.abs();
    let raw = match digits {
        Some(d) => alloc::format!("{abs:.d$e}"),
        None => alloc::format!("{abs:e}"),
    };
    let (mant, exp_str) = raw.split_once('e').unwrap_or((raw.as_str(), "0"));
    let exp_val: i32 = exp_str.parse().unwrap_or(0);
    let sign_exp = if exp_val >= 0 { '+' } else { '-' };
    let exp_abs = exp_val.abs();
    let prefix = if neg { "-" } else { "" };
    alloc::format!("{prefix}{mant}e{sign_exp}{exp_abs}")
}

/// Formatea con `precision` cifras significativas (`Number.prototype.toPrecision`).
pub fn to_precision(val: f64, precision: usize) -> String {
    if val.is_nan() {
        return String::from("NaN");
    }
    if val.is_infinite() {
        return String::from(if val.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        });
    }
    let abs = val.abs();
    if abs == 0.0 {
        return if precision == 1 {
            String::from("0")
        } else {
            alloc::format!("0.{}", "0".repeat(precision - 1))
        };
    }
    let exp = crate::math::floor(crate::math::log10(abs)) as i32;
    if exp < -6 || exp >= precision as i32 {
        return to_exponential(val, Some(precision - 1));
    }
    let frac = (precision as i32 - 1 - exp).max(0) as usize;
    to_fixed(val, frac)
}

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

/// Implementación `Number.prototype.toString(radix)` acorde a ECMA-262 `#![no_std]`.
pub fn to_string_radix(val: f64, radix: u32) -> Result<String, crate::BuiltinError> {
    if !(2..=36).contains(&radix) {
        return Err(crate::BuiltinError::Throw(
            negu_runtime::JsErrorKind::RangeError,
            "toString() radix argument must be between 2 and 36",
        ));
    }
    if val.is_nan() {
        return Ok(String::from("NaN"));
    }
    if val == 0.0 {
        return Ok(String::from("0"));
    }
    if val.is_infinite() {
        return Ok(String::from(if val.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }));
    }
    if radix == 10 {
        return Ok(format_number_js(val));
    }
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = String::new();
    let neg = val.is_sign_negative();
    if neg {
        out.push('-');
    }
    let abs = val.abs();
    let r = radix as f64;
    let int_part = crate::math::floor(abs);
    let mut frac = abs - int_part;

    // Parte entera: dividir repetidamente por la base con delta IEEE-754.
    let mut int_digits = alloc::vec::Vec::new();
    let mut n = int_part;
    if n == 0.0 {
        int_digits.push(b'0');
    } else {
        while n > 0.0 {
            let rem = n % r;
            let idx = (rem as usize).min(radix as usize - 1);
            int_digits.push(DIGITS[idx]);
            n = crate::math::floor(n / r);
        }
        int_digits.reverse();
    }
    for d in int_digits {
        out.push(d as char);
    }

    if frac != 0.0 {
        out.push('.');
        // Cota de precisión: como máximo 64 dígitos fraccionarios (IEEE-754 f64 tiene 53 bits).
        let mut delta = 0.5 * f64::EPSILON * abs.max(1.0);
        for _ in 0..64 {
            frac *= r;
            delta *= r;
            let digit = crate::math::floor(frac);
            let idx = (digit as usize).min(radix as usize - 1);
            out.push(DIGITS[idx] as char);
            frac -= digit;
            if frac <= delta || frac == 0.0 {
                break;
            }
        }
    }
    Ok(out)
}
