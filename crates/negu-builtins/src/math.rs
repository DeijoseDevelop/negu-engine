//! Operaciones base de `Math` (`ADR-0010`).
//!
//! Implementación pura `#![no_std]` (sin `libm` externo ni `std`).
//! No se implementa `Math.random` sin capacidad explícita de entropía del
//! host (especificación v4.0 §20).

const TWO_52: f64 = 4_503_599_627_370_496.0; // 2^52

#[inline]
pub fn abs(x: f64) -> f64 {
    x.abs()
}

#[inline]
pub fn trunc(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 || x.abs() >= TWO_52 {
        return x;
    }
    let truncated = (x as i64) as f64;
    if truncated == 0.0 && x.is_sign_negative() {
        -0.0
    } else {
        truncated
    }
}

#[inline]
pub fn floor(x: f64) -> f64 {
    let t = trunc(x);
    if t.is_nan() || t == x || x >= 0.0 {
        t
    } else {
        t - 1.0
    }
}

#[inline]
pub fn ceil(x: f64) -> f64 {
    let t = trunc(x);
    if t.is_nan() || t == x || x <= 0.0 {
        t
    } else {
        t + 1.0
    }
}

#[inline]
pub fn round(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let f = floor(x);
    if x - f >= 0.5 { f + 1.0 } else { f }
}

/// Raíz cuadrada IEEE 754 por método de Newton-Raphson `#![no_std]`.
pub fn sqrt(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 || x == f64::INFINITY {
        return x;
    }
    if x < 0.0 {
        return f64::NAN;
    }
    // Semilla inicial dividiendo el exponente sesgado por 2.
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let half_exp = (exp / 2 + 1023) as u64;
    let mut g = f64::from_bits(half_exp << 52);
    for _ in 0..8 {
        let next = 0.5 * (g + x / g);
        if next == g {
            break;
        }
        g = next;
    }
    g
}

#[inline]
pub fn sign(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        x
    } else if x > 0.0 {
        1.0
    } else {
        -1.0
    }
}

#[inline]
pub fn imul(a: i32, b: i32) -> i32 {
    a.wrapping_mul(b)
}

#[inline]
pub fn clz32(x: u32) -> u32 {
    x.leading_zeros()
}
