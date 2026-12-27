//! Operaciones de `Math` (`ADR-0010`, `ADR-0021`).
//!
//! Implementación pura `#![no_std]` (sin `libm` externo ni `std`).
//! No se implementa `Math.random` sin capacidad explícita de entropía del
//! host (especificación v4.0 §20).

use core::f64::consts::{FRAC_PI_2, FRAC_PI_4, LN_2, LN_10, PI};

const TWO_52: f64 = 4_503_599_627_370_496.0; // 2^52
const TWO_PI: f64 = core::f64::consts::TAU;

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
    if (-0.5..0.0).contains(&x) {
        return -0.0;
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

#[inline]
pub fn fround(x: f64) -> f64 {
    (x as f32) as f64
}

fn reduce_angle(x: f64) -> f64 {
    let mut r = x % TWO_PI;
    if r > PI {
        r -= TWO_PI;
    } else if r < -PI {
        r += TWO_PI;
    }
    r
}

fn sin_cos_kernel(r: f64) -> (f64, f64) {
    // r en [-pi/4, pi/4]: serie de Taylor de orden alto converge a precisión f64.
    let x2 = r * r;
    let mut s_term = r;
    let mut s = r;
    let mut c_term = 1.0;
    let mut c = 1.0;
    for k in 1..12 {
        c_term *= -x2 / ((2 * k - 1) * (2 * k)) as f64;
        c += c_term;
        s_term *= -x2 / ((2 * k) * (2 * k + 1)) as f64;
        s += s_term;
    }
    (s, c)
}

pub fn sin_cos(x: f64) -> (f64, f64) {
    if !x.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    if x == 0.0 {
        return (x, 1.0);
    }
    let r = reduce_angle(x);
    let q = round(r / FRAC_PI_2) as i32;
    let t = r - (q as f64) * FRAC_PI_2;
    let (s, c) = sin_cos_kernel(t);
    match q.rem_euclid(4) {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

#[inline]
pub fn sin(x: f64) -> f64 {
    sin_cos(x).0
}

#[inline]
pub fn cos(x: f64) -> f64 {
    sin_cos(x).1
}

#[inline]
pub fn tan(x: f64) -> f64 {
    let (s, c) = sin_cos(x);
    s / c
}

pub fn atan(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        return x;
    }
    if x.is_infinite() {
        return if x.is_sign_negative() {
            -FRAC_PI_2
        } else {
            FRAC_PI_2
        };
    }
    let neg = x < 0.0;
    let mut a = x.abs();
    let mut inverted = false;
    if a > 1.0 {
        a = 1.0 / a;
        inverted = true;
    }
    let mut reduced = false;
    if a > 0.414_213_562_373_095_03 {
        // tan(pi/8) = sqrt(2) - 1
        a = (a - 1.0) / (a + 1.0);
        reduced = true;
    }
    let a2 = a * a;
    let mut sum = a;
    let mut term = a;
    for k in 1..20 {
        term *= -a2;
        sum += term / (2 * k + 1) as f64;
    }
    if reduced {
        sum += FRAC_PI_4;
    }
    if inverted {
        sum = FRAC_PI_2 - sum;
    }
    if neg { -sum } else { sum }
}

pub fn atan2(y: f64, x: f64) -> f64 {
    if y.is_nan() || x.is_nan() {
        return f64::NAN;
    }
    if x > 0.0 {
        atan(y / x)
    } else if x < 0.0 {
        if y >= 0.0 {
            atan(y / x) + PI
        } else {
            atan(y / x) - PI
        }
    } else if y > 0.0 {
        FRAC_PI_2
    } else if y < 0.0 {
        -FRAC_PI_2
    } else if x.is_sign_negative() {
        if y.is_sign_negative() { -PI } else { PI }
    } else {
        y
    }
}

pub fn asin(x: f64) -> f64 {
    if x.is_nan() || !(-1.0..=1.0).contains(&x) {
        return f64::NAN;
    }
    if x == 1.0 {
        return FRAC_PI_2;
    }
    if x == -1.0 {
        return -FRAC_PI_2;
    }
    atan(x / sqrt(1.0 - x * x))
}

pub fn acos(x: f64) -> f64 {
    if x.is_nan() || !(-1.0..=1.0).contains(&x) {
        return f64::NAN;
    }
    FRAC_PI_2 - asin(x)
}

pub fn exp(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x > 709.782_712_893_384 {
        return f64::INFINITY;
    }
    if x < -745.133_219_101_941_2 {
        return 0.0;
    }
    if x == 0.0 {
        return 1.0;
    }
    let k = round(x / LN_2) as i32;
    let r = x - (k as f64) * LN_2;
    let mut term = 1.0;
    let mut sum = 1.0;
    for i in 1..20 {
        term *= r / i as f64;
        sum += term;
        if term.abs() < 1e-17 {
            break;
        }
    }
    if k >= 0 {
        let mut factor = 1.0;
        let mut rem = k;
        let mut base = 2.0;
        while rem > 0 {
            if (rem & 1) != 0 {
                factor *= base;
            }
            base *= base;
            rem >>= 1;
        }
        sum * factor
    } else {
        let mut factor = 1.0;
        let mut rem = -k;
        let mut base = 0.5;
        while rem > 0 {
            if (rem & 1) != 0 {
                factor *= base;
            }
            base *= base;
            rem >>= 1;
        }
        sum * factor
    }
}

pub fn expm1(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        return x;
    }
    if x.abs() < 1e-5 {
        let x2 = x * x;
        return x + 0.5 * x2 + (x2 * x) / 6.0;
    }
    exp(x) - 1.0
}

pub fn log(x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x == f64::INFINITY {
        return f64::INFINITY;
    }
    let bits = x.to_bits();
    let mut exp2 = ((bits >> 52) & 0x7ff) as i32 - 1023;
    let mut m = if exp2 == -1023 {
        // Subnormal: normalizar multiplicando por 2^52.
        let norm = x * TWO_52;
        let nb = norm.to_bits();
        exp2 = ((nb >> 52) & 0x7ff) as i32 - 1023 - 52;
        f64::from_bits((nb & 0x000f_ffff_ffff_ffff) | (1023u64 << 52))
    } else {
        f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | (1023u64 << 52))
    };
    if m > core::f64::consts::SQRT_2 {
        m *= 0.5;
        exp2 += 1;
    }
    // ln(m) = 2 * atanh((m-1)/(m+1))
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    let mut term = t;
    let mut sum = t;
    for k in 1..20 {
        term *= t2;
        sum += term / (2 * k + 1) as f64;
        if term.abs() < 1e-17 {
            break;
        }
    }
    2.0 * sum + (exp2 as f64) * LN_2
}

#[inline]
pub fn log1p(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        return x;
    }
    if x.abs() < 1e-5 {
        let x2 = x * x;
        return x - 0.5 * x2 + (x2 * x) / 3.0;
    }
    log(1.0 + x)
}

#[inline]
pub fn log2(x: f64) -> f64 {
    log(x) / LN_2
}

#[inline]
pub fn log10(x: f64) -> f64 {
    log(x) / LN_10
}

pub fn cbrt(x: f64) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let neg = x < 0.0;
    let a = x.abs();
    let bits = a.to_bits();
    let exp = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let third = (exp / 3 + 1023) as u64;
    let mut g = f64::from_bits(third << 52);
    for _ in 0..12 {
        let next = (2.0 * g + a / (g * g)) / 3.0;
        if next == g {
            break;
        }
        g = next;
    }
    if neg { -g } else { g }
}

pub fn hypot(values: &[f64]) -> f64 {
    let mut max = 0.0f64;
    let mut has_nan = false;
    for &v in values {
        if v.is_infinite() {
            return f64::INFINITY;
        }
        if v.is_nan() {
            has_nan = true;
        }
        let a = v.abs();
        if a > max {
            max = a;
        }
    }
    if has_nan {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0;
    for &v in values {
        let r = v / max;
        sum += r * r;
    }
    max * sqrt(sum)
}

#[inline]
pub fn sinh(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    if x.abs() < 1e-4 {
        return x + (x * x * x) / 6.0;
    }
    0.5 * (exp(x) - exp(-x))
}

#[inline]
pub fn cosh(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }
    0.5 * (exp(x) + exp(-x))
}

#[inline]
pub fn tanh(x: f64) -> f64 {
    if x.is_nan() || x == 0.0 {
        return x;
    }
    if x > 20.0 {
        return 1.0;
    }
    if x < -20.0 {
        return -1.0;
    }
    let e2 = exp(2.0 * x);
    (e2 - 1.0) / (e2 + 1.0)
}

/// Normaliza un número de entropía aportado por el host al rango `[0, 1)`.
#[inline]
pub fn normalize_random(v: f64) -> f64 {
    if !v.is_finite() || v < 0.0 {
        return 0.0;
    }
    if v >= 1.0 {
        let frac = v - floor(v);
        if !(0.0..1.0).contains(&frac) {
            0.0
        } else {
            frac
        }
    } else {
        v
    }
}
