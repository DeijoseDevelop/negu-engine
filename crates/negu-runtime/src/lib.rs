//! Representación de valores `Compact64` (NaN-boxing IEEE 754) y operaciones
//! numéricas/de comparación compartidas por los niveles de ejecución.
//!
//! Todos los `f64` finitos, `±0.0`, `±Infinity` y el NaN canónico positivo
//! (`0x7ff8_0000_0000_0000`) viven directamente en 64 bits. Los tipos
//! etiquetados ocupan el rango de quiet NaN negativo (`0xfff8..=0xffff` en
//! los 16 bits superiores), completamente disjunto del dominio numérico tras
//! canonicalizar cualquier NaN entrante. Cero `unsafe`: solo `to_bits`/`from_bits`.
#![no_std]

pub mod atom;
pub mod bigint;
pub mod shape;
pub mod string;

pub use atom::{AtomId, AtomTable};
pub use bigint::JsBigInt;
pub use shape::{
    DICT_THRESHOLD, INLINE_SLOTS, PropertyAttrs, PropertyDescriptor, Shape, ShapeId, ShapeTable,
};
pub use string::{JsString, format_number_js};

/// Clases estándar de error ECMAScript (capa 1, especificación §15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsErrorKind {
    Error,
    TypeError,
    RangeError,
    SyntaxError,
    ReferenceError,
    EvalError,
    URIError,
}

impl JsErrorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::TypeError => "TypeError",
            Self::RangeError => "RangeError",
            Self::SyntaxError => "SyntaxError",
            Self::ReferenceError => "ReferenceError",
            Self::EvalError => "EvalError",
            Self::URIError => "URIError",
        }
    }
}

pub const CANONICAL_NAN_BITS: u64 = 0x7ff8_0000_0000_0000;
const TAG_BASE: u64 = 0xfff8_0000_0000_0000;
const TAG_MASK: u64 = 0xffff_0000_0000_0000;
const PAYLOAD_MASK: u64 = 0x0000_0000_ffff_ffff;

const TAG_IMM: u64 = 0xfff8_0000_0000_0000;
const TAG_INT32: u64 = 0xfff9_0000_0000_0000;
const TAG_OBJECT: u64 = 0xfffa_0000_0000_0000;
const TAG_STRING: u64 = 0xfffb_0000_0000_0000;
const TAG_SYMBOL: u64 = 0xfffc_0000_0000_0000;
const TAG_BIGINT: u64 = 0xfffd_0000_0000_0000;

const IMM_UNDEFINED: u64 = 0;
const IMM_NULL: u64 = 1;
const IMM_FALSE: u64 = 2;
const IMM_TRUE: u64 = 3;
const IMM_UNINITIALIZED: u64 = 4;
const IMM_HOLE: u64 = 5;

/// Referencia opaca de 32 bits a un objeto del heap (desacoplada del ancho de puntero).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjectHandle(pub u32);

/// Referencia opaca de 32 bits a una cadena administrada.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StringHandle(pub u32);

/// Identificador opaco de 32 bits de un `Symbol`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SymbolId(pub u32);

/// Referencia opaca de 32 bits a un `BigInt` administrado en el heap (`ADR-0022`).
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BigIntHandle(pub u32);

/// Valor ECMAScript empaquetado en 64 bits (`Compact64`).
///
/// No implementa `PartialEq` para evitar confundir igualdad bit-a-bit con
/// `StrictEquality` (`===`) o `SameValue` (`Object.is`).
#[repr(transparent)]
#[derive(Clone, Copy, Debug)]
pub struct Value(u64);

const _: () = {
    assert!(core::mem::size_of::<Value>() == 8);
    assert!(core::mem::align_of::<Value>() == 8);
    assert!(core::mem::size_of::<ObjectHandle>() == 4);
    assert!(core::mem::size_of::<StringHandle>() == 4);
    assert!(core::mem::size_of::<SymbolId>() == 4);
};

impl Value {
    pub const UNDEFINED: Self = Self(TAG_IMM | IMM_UNDEFINED);
    pub const NULL: Self = Self(TAG_IMM | IMM_NULL);
    pub const FALSE: Self = Self(TAG_IMM | IMM_FALSE);
    pub const TRUE: Self = Self(TAG_IMM | IMM_TRUE);
    /// Sentinel interno para variables `let`/`const` en TDZ (Fase 3).
    pub const UNINITIALIZED: Self = Self(TAG_IMM | IMM_UNINITIALIZED);
    /// Sentinel interno para huecos de arrays dispersos/literales (`[1, , 3]`).
    pub const HOLE: Self = Self(TAG_IMM | IMM_HOLE);
    pub const NAN: Self = Self(CANONICAL_NAN_BITS);

    #[inline]
    pub fn from_f64(value: f64) -> Self {
        if value.is_nan() {
            Self(CANONICAL_NAN_BITS)
        } else {
            Self(value.to_bits())
        }
    }

    #[inline]
    pub const fn from_int32(value: i32) -> Self {
        Self(TAG_INT32 | (value as u32 as u64))
    }

    #[inline]
    pub const fn from_bool(value: bool) -> Self {
        if value { Self::TRUE } else { Self::FALSE }
    }

    #[inline]
    pub const fn from_object(handle: ObjectHandle) -> Self {
        Self(TAG_OBJECT | handle.0 as u64)
    }

    #[inline]
    pub const fn from_string(handle: StringHandle) -> Self {
        Self(TAG_STRING | handle.0 as u64)
    }

    #[inline]
    pub const fn from_symbol(id: SymbolId) -> Self {
        Self(TAG_SYMBOL | id.0 as u64)
    }

    #[inline]
    pub const fn from_bigint(handle: BigIntHandle) -> Self {
        Self(TAG_BIGINT | handle.0 as u64)
    }

    #[inline]
    pub const fn raw_bits(self) -> u64 {
        self.0
    }

    /// Uso interno entre crates del núcleo para reconstruir un `Value`
    /// previamente almacenado en el búfer fijo sin perder sentinels internos.
    #[inline]
    pub const fn from_raw_bits_internal(bits: u64) -> Self {
        Self(bits)
    }

    /// Reconstruye un `Value` desde bits externos (por ejemplo `NeguValue` en FFI)
    /// rechazando sentinels internos (`UNINITIALIZED`, `HOLE`) y etiquetas inválidas.
    /// Cualquier NaN en el dominio IEEE 754 se normaliza al NaN canónico.
    #[inline]
    pub fn from_raw_bits_checked(bits: u64) -> Option<Self> {
        if bits < TAG_BASE {
            if f64::from_bits(bits).is_nan() {
                Some(Self::NAN)
            } else {
                Some(Self(bits))
            }
        } else {
            match bits & TAG_MASK {
                TAG_INT32 | TAG_OBJECT | TAG_STRING | TAG_SYMBOL | TAG_BIGINT => Some(Self(bits)),
                TAG_IMM => match bits & PAYLOAD_MASK {
                    IMM_UNDEFINED | IMM_NULL | IMM_FALSE | IMM_TRUE => Some(Self(bits)),
                    _ => None,
                },
                _ => None,
            }
        }
    }

    #[inline]
    pub const fn is_float(self) -> bool {
        self.0 < TAG_BASE
    }

    #[inline]
    pub const fn is_int32(self) -> bool {
        (self.0 & TAG_MASK) == TAG_INT32
    }

    #[inline]
    pub const fn is_number(self) -> bool {
        self.is_float() || self.is_int32()
    }

    #[inline]
    pub const fn is_undefined(self) -> bool {
        self.0 == Self::UNDEFINED.0
    }

    #[inline]
    pub const fn is_null(self) -> bool {
        self.0 == Self::NULL.0
    }

    #[inline]
    pub const fn is_bool(self) -> bool {
        self.0 == Self::FALSE.0 || self.0 == Self::TRUE.0
    }

    #[inline]
    pub const fn is_uninitialized(self) -> bool {
        self.0 == Self::UNINITIALIZED.0
    }

    #[inline]
    pub const fn is_hole(self) -> bool {
        self.0 == Self::HOLE.0
    }

    #[inline]
    pub const fn is_object(self) -> bool {
        (self.0 & TAG_MASK) == TAG_OBJECT
    }

    #[inline]
    pub const fn is_string(self) -> bool {
        (self.0 & TAG_MASK) == TAG_STRING
    }

    #[inline]
    pub const fn is_symbol(self) -> bool {
        (self.0 & TAG_MASK) == TAG_SYMBOL
    }

    #[inline]
    pub const fn is_bigint(self) -> bool {
        (self.0 & TAG_MASK) == TAG_BIGINT
    }

    #[inline]
    pub const fn is_nan(self) -> bool {
        self.0 == CANONICAL_NAN_BITS
    }

    #[inline]
    pub const fn is_neg_zero(self) -> bool {
        self.0 == (-0.0f64).to_bits()
    }

    #[inline]
    pub const fn as_int32(self) -> Option<i32> {
        if self.is_int32() {
            Some((self.0 & PAYLOAD_MASK) as u32 as i32)
        } else {
            None
        }
    }

    #[inline]
    pub fn as_number(self) -> Option<f64> {
        if self.is_int32() {
            Some(((self.0 & PAYLOAD_MASK) as u32 as i32) as f64)
        } else if self.is_float() {
            Some(f64::from_bits(self.0))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_bool(self) -> Option<bool> {
        if self.0 == Self::TRUE.0 {
            Some(true)
        } else if self.0 == Self::FALSE.0 {
            Some(false)
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_object(self) -> Option<ObjectHandle> {
        if self.is_object() {
            Some(ObjectHandle((self.0 & PAYLOAD_MASK) as u32))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_string(self) -> Option<StringHandle> {
        if self.is_string() {
            Some(StringHandle((self.0 & PAYLOAD_MASK) as u32))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_symbol(self) -> Option<SymbolId> {
        if self.is_symbol() {
            Some(SymbolId((self.0 & PAYLOAD_MASK) as u32))
        } else {
            None
        }
    }

    #[inline]
    pub const fn as_bigint(self) -> Option<BigIntHandle> {
        if self.is_bigint() {
            Some(BigIntHandle((self.0 & PAYLOAD_MASK) as u32))
        } else {
            None
        }
    }

    /// Semántica ECMA-262 `StrictEquality` (`===`) para valores primitivos y
    /// referencias; no realiza coerciones de tipo.
    #[inline]
    pub fn strict_eq(self, other: Self) -> bool {
        if self.is_number() && other.is_number() {
            if let (Some(a), Some(b)) = (self.as_int32(), other.as_int32()) {
                return a == b;
            }
            return match (self.as_number(), other.as_number()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
        }
        self.0 == other.0
    }

    /// Semántica ECMA-262 `SameValue` (`Object.is`): `NaN` iguala a `NaN` y
    /// `+0.0` se distingue de `-0.0`, incluso entre `Int32(0)` y `Number(+0.0)`.
    #[inline]
    pub fn same_value(self, other: Self) -> bool {
        if self.is_number() && other.is_number() {
            return match (self.as_number(), other.as_number()) {
                (Some(a), Some(b)) => a.to_bits() == b.to_bits(),
                _ => false,
            };
        }
        self.0 == other.0
    }

    /// Conversión `ToBoolean` para valores que no requieren consultar el heap
    /// de strings (`String` devuelve `None` hasta que exista `negu-builtins`).
    #[inline]
    pub fn to_bool_primitive(self) -> Option<bool> {
        if let Some(n) = self.as_int32() {
            return Some(n != 0);
        }
        if self.is_float() {
            let f = f64::from_bits(self.0);
            return Some(f != 0.0 && !f.is_nan());
        }
        if self.is_undefined() || self.is_null() || self.0 == Self::FALSE.0 {
            return Some(false);
        }
        if self.0 == Self::TRUE.0 || self.is_object() || self.is_symbol() {
            return Some(true);
        }
        None
    }
}

/// Conversión ECMA-262 `ToInt32` para operaciones de bits sobre `f64` en `#![no_std]`.
#[inline]
pub fn to_int32_bits(value: f64) -> i32 {
    if !value.is_finite() || value == 0.0 {
        return 0;
    }
    let abs = if value < 0.0 { -value } else { value };
    let truncated = if value < 0.0 {
        -floor_f64(abs)
    } else {
        floor_f64(abs)
    };
    const TWO_32: f64 = 4_294_967_296.0;
    let rem = truncated % TWO_32;
    let wrapped = if rem < 0.0 { rem + TWO_32 } else { rem };
    (wrapped as u32) as i32
}

/// Conversión ECMA-262 `ToUint32`.
#[inline]
pub fn to_uint32_bits(value: f64) -> u32 {
    to_int32_bits(value) as u32
}

#[inline]
fn floor_f64(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    if x >= 4_503_599_627_370_496.0 || x <= -4_503_599_627_370_496.0 {
        return x;
    }
    let t = (x as i64) as f64;
    if t > x { t - 1.0 } else { t }
}

/// Exponenciación `x ** y` en `#![no_std]` respetando casos especiales ECMA-262.
pub fn pow_f64(base: f64, exp: f64) -> f64 {
    if exp.is_nan() {
        return f64::NAN;
    }
    if exp == 0.0 {
        return 1.0;
    }
    if base.is_nan() {
        return f64::NAN;
    }
    if exp.is_infinite() {
        let abs = if base < 0.0 { -base } else { base };
        if abs == 1.0 {
            return f64::NAN;
        }
        return if (abs > 1.0) == exp.is_sign_positive() {
            f64::INFINITY
        } else {
            0.0
        };
    }
    if base == 0.0 {
        let is_odd = exp.is_finite() && floor_f64(exp) == exp && (exp % 2.0 != 0.0);
        let neg = base.is_sign_negative() && is_odd;
        return if exp > 0.0 {
            if neg { -0.0 } else { 0.0 }
        } else if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if base.is_infinite() {
        let is_odd = exp.is_finite() && floor_f64(exp) == exp && (exp % 2.0 != 0.0);
        let neg = base.is_sign_negative() && is_odd;
        return if exp > 0.0 {
            if neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }
        } else if neg {
            -0.0
        } else {
            0.0
        };
    }
    if floor_f64(exp) == exp && exp >= i64::MIN as f64 && exp <= i64::MAX as f64 {
        let mut n = exp as i64;
        let neg_exp = n < 0;
        let mut b = base;
        let mut acc = 1.0f64;
        if neg_exp {
            n = n.saturating_neg();
        }
        let mut un = n as u64;
        while un > 0 {
            if un & 1 == 1 {
                acc *= b;
            }
            un >>= 1;
            if un > 0 {
                b *= b;
            }
        }
        return if neg_exp { 1.0 / acc } else { acc };
    }
    if base < 0.0 {
        return f64::NAN;
    }
    exp_f64(exp * ln_f64(base))
}

fn ln_f64(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return if x == 0.0 {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        };
    }
    let mut v = x;
    let mut k = 0i32;
    while v >= 2.0 {
        v *= 0.5;
        k += 1;
    }
    while v < 1.0 {
        v *= 2.0;
        k -= 1;
    }
    let y = (v - 1.0) / (v + 1.0);
    let y2 = y * y;
    let mut term = y;
    let mut sum = y;
    for i in 1..24 {
        term *= y2;
        sum += term / (2 * i + 1) as f64;
    }
    2.0 * sum + (k as f64) * core::f64::consts::LN_2
}

fn exp_f64(x: f64) -> f64 {
    if x > 709.78 {
        return f64::INFINITY;
    }
    if x < -745.13 {
        return 0.0;
    }
    let ln2 = core::f64::consts::LN_2;
    let k = floor_f64(x / ln2 + 0.5) as i32;
    let r = x - (k as f64) * ln2;
    let mut term = 1.0f64;
    let mut sum = 1.0f64;
    for i in 1..25 {
        term *= r / i as f64;
        sum += term;
    }
    let mut result = sum;
    if k > 0 {
        for _ in 0..k {
            result *= 2.0;
        }
    } else if k < 0 {
        for _ in 0..(-k) {
            result *= 0.5;
        }
    }
    result
}

/// Operaciones numéricas y relacionales ECMAScript compartidas por todas las
/// VMs de la Fase 1. Devuelven `None` cuando algún operando no es numérico.
pub mod ops {
    use super::{Value, pow_f64, to_int32_bits, to_uint32_bits};

    #[inline]
    pub fn add(lhs: Value, rhs: Value) -> Option<Value> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return Some(match a.checked_add(b) {
                Some(sum) => Value::from_int32(sum),
                None => Value::from_f64(a as f64 + b as f64),
            });
        }
        Some(Value::from_f64(lhs.as_number()? + rhs.as_number()?))
    }

    #[inline]
    pub fn sub(lhs: Value, rhs: Value) -> Option<Value> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return Some(match a.checked_sub(b) {
                Some(diff) => Value::from_int32(diff),
                None => Value::from_f64(a as f64 - b as f64),
            });
        }
        Some(Value::from_f64(lhs.as_number()? - rhs.as_number()?))
    }

    #[inline]
    pub fn mul(lhs: Value, rhs: Value) -> Option<Value> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32())
            && let Some(prod) = a.checked_mul(b)
            // En ECMA-262, multiplicar cero por un negativo produce -0.0.
            && (prod != 0 || (a >= 0 && b >= 0))
        {
            return Some(Value::from_int32(prod));
        }
        Some(Value::from_f64(lhs.as_number()? * rhs.as_number()?))
    }

    #[inline]
    pub fn div(lhs: Value, rhs: Value) -> Option<Value> {
        Some(Value::from_f64(lhs.as_number()? / rhs.as_number()?))
    }

    #[inline]
    pub fn rem(lhs: Value, rhs: Value) -> Option<Value> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32())
            && b != 0
            && !(a == i32::MIN && b == -1)
        {
            let r = a % b;
            // En ECMA-262, el resto conserva el signo del dividendo cuando es 0.
            if r != 0 || a >= 0 {
                return Some(Value::from_int32(r));
            }
        }
        Some(Value::from_f64(lhs.as_number()? % rhs.as_number()?))
    }

    #[inline]
    pub fn pow(lhs: Value, rhs: Value) -> Option<Value> {
        Some(Value::from_f64(pow_f64(lhs.as_number()?, rhs.as_number()?)))
    }

    #[inline]
    pub fn bit_and(lhs: Value, rhs: Value) -> Option<Value> {
        Some(Value::from_int32(
            to_int32_bits(lhs.as_number()?) & to_int32_bits(rhs.as_number()?),
        ))
    }

    #[inline]
    pub fn bit_or(lhs: Value, rhs: Value) -> Option<Value> {
        Some(Value::from_int32(
            to_int32_bits(lhs.as_number()?) | to_int32_bits(rhs.as_number()?),
        ))
    }

    #[inline]
    pub fn bit_xor(lhs: Value, rhs: Value) -> Option<Value> {
        Some(Value::from_int32(
            to_int32_bits(lhs.as_number()?) ^ to_int32_bits(rhs.as_number()?),
        ))
    }

    #[inline]
    pub fn shl(lhs: Value, rhs: Value) -> Option<Value> {
        let l = to_int32_bits(lhs.as_number()?);
        let r = to_uint32_bits(rhs.as_number()?) & 0x1f;
        Some(Value::from_int32(l.wrapping_shl(r)))
    }

    #[inline]
    pub fn shr(lhs: Value, rhs: Value) -> Option<Value> {
        let l = to_int32_bits(lhs.as_number()?);
        let r = to_uint32_bits(rhs.as_number()?) & 0x1f;
        Some(Value::from_int32(l.wrapping_shr(r)))
    }

    #[inline]
    pub fn ushr(lhs: Value, rhs: Value) -> Option<Value> {
        let l = to_uint32_bits(lhs.as_number()?);
        let r = to_uint32_bits(rhs.as_number()?) & 0x1f;
        let v = l.wrapping_shr(r);
        if let Ok(i) = i32::try_from(v) {
            Some(Value::from_int32(i))
        } else {
            Some(Value::from_f64(v as f64))
        }
    }

    #[inline]
    pub fn neg(value: Value) -> Option<Value> {
        if let Some(a) = value.as_int32()
            && a != 0
            && a != i32::MIN
        {
            return Some(Value::from_int32(-a));
        }
        Some(Value::from_f64(-value.as_number()?))
    }

    #[inline]
    pub fn lt(lhs: Value, rhs: Value) -> Option<bool> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return Some(a < b);
        }
        Some(lhs.as_number()? < rhs.as_number()?)
    }

    #[inline]
    pub fn le(lhs: Value, rhs: Value) -> Option<bool> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return Some(a <= b);
        }
        Some(lhs.as_number()? <= rhs.as_number()?)
    }

    #[inline]
    pub fn gt(lhs: Value, rhs: Value) -> Option<bool> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return Some(a > b);
        }
        Some(lhs.as_number()? > rhs.as_number()?)
    }

    #[inline]
    pub fn ge(lhs: Value, rhs: Value) -> Option<bool> {
        if let (Some(a), Some(b)) = (lhs.as_int32(), rhs.as_int32()) {
            return Some(a >= b);
        }
        Some(lhs.as_number()? >= rhs.as_number()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_special_floats_and_canonicalizes_nans() {
        let samples = [
            0.0,
            -0.0,
            f64::MIN_POSITIVE,
            f64::from_bits(1),
            (1u64 << 53).wrapping_sub(1) as f64,
            (1u64 << 53) as f64,
            ((1u64 << 53) + 2) as f64,
            f64::MAX,
            f64::MIN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ];
        for sample in samples {
            let v = Value::from_f64(sample);
            assert!(v.is_float());
            assert!(v.is_number());
            assert_eq!(v.as_number().unwrap().to_bits(), sample.to_bits());
        }
        assert!(Value::from_f64(-0.0).is_neg_zero());
        assert!(!Value::from_f64(0.0).is_neg_zero());

        // Payloads de NaN (incluidos negativos que solapan con los tags)
        // deben canonicalizarse sin convertirse en objetos/enteros falsos.
        let tricky_nans = [
            f64::NAN.to_bits(),
            0x7ff0_0000_0000_0001,
            0xfff0_0000_0000_0001,
            0xfff8_0000_0000_0000,
            0xfff9_0000_0000_002a,
            0xfffa_1234_5678_9abc,
            0xffff_ffff_ffff_ffff,
        ];
        for bits in tricky_nans {
            let v = Value::from_f64(f64::from_bits(bits));
            assert!(v.is_nan(), "no se canonicalizó {bits:#x}");
            assert!(v.is_float());
            assert!(!v.is_int32());
            assert!(!v.is_object());
            assert_eq!(v.raw_bits(), CANONICAL_NAN_BITS);
        }
    }

    #[test]
    fn round_trips_int32_immediates_and_handles() {
        for n in [i32::MIN, -1, 0, 1, 42, i32::MAX] {
            let v = Value::from_int32(n);
            assert!(v.is_int32());
            assert!(v.is_number());
            assert_eq!(v.as_int32(), Some(n));
            assert_eq!(v.as_number(), Some(n as f64));
        }
        assert!(Value::UNDEFINED.is_undefined());
        assert!(Value::NULL.is_null());
        assert_eq!(Value::from_bool(false).as_bool(), Some(false));
        assert_eq!(Value::from_bool(true).as_bool(), Some(true));
        assert_eq!(
            Value::from_object(ObjectHandle(u32::MAX)).as_object(),
            Some(ObjectHandle(u32::MAX))
        );
        assert_eq!(
            Value::from_string(StringHandle(7)).as_string(),
            Some(StringHandle(7))
        );
        assert_eq!(
            Value::from_symbol(SymbolId(99)).as_symbol(),
            Some(SymbolId(99))
        );
    }

    #[test]
    fn distinguishes_strict_equality_and_same_value() {
        let pos_zero = Value::from_f64(0.0);
        let neg_zero = Value::from_f64(-0.0);
        let int_zero = Value::from_int32(0);
        let int_three = Value::from_int32(3);
        let flt_three = Value::from_f64(3.0);

        assert!(pos_zero.strict_eq(neg_zero));
        assert!(!pos_zero.same_value(neg_zero));
        assert!(int_zero.strict_eq(neg_zero));
        assert!(!int_zero.same_value(neg_zero));
        assert!(int_zero.same_value(pos_zero));
        assert!(int_three.strict_eq(flt_three));
        assert!(int_three.same_value(flt_three));
        assert!(!Value::NAN.strict_eq(Value::NAN));
        assert!(Value::NAN.same_value(Value::NAN));
        assert!(!Value::UNDEFINED.strict_eq(Value::NULL));
        assert!(Value::UNDEFINED.strict_eq(Value::UNDEFINED));
    }

    #[test]
    fn from_raw_bits_checked_accepts_public_values_and_rejects_sentinels() {
        assert_eq!(
            Value::from_raw_bits_checked(Value::UNDEFINED.raw_bits()).map(Value::is_undefined),
            Some(true)
        );
        assert_eq!(
            Value::from_raw_bits_checked(Value::NULL.raw_bits()).map(Value::is_null),
            Some(true)
        );
        assert_eq!(
            Value::from_raw_bits_checked(Value::TRUE.raw_bits()).and_then(Value::as_bool),
            Some(true)
        );
        assert_eq!(
            Value::from_raw_bits_checked(Value::from_int32(-42).raw_bits())
                .and_then(Value::as_int32),
            Some(-42)
        );
        assert_eq!(
            Value::from_raw_bits_checked(0x7ff8_0000_0000_1234).map(Value::is_nan),
            Some(true)
        );
        assert!(Value::from_raw_bits_checked(Value::UNINITIALIZED.raw_bits()).is_none());
        assert!(Value::from_raw_bits_checked(Value::HOLE.raw_bits()).is_none());
        assert_eq!(
            Value::from_raw_bits_checked(Value::from_bigint(BigIntHandle(7)).raw_bits())
                .and_then(Value::as_bigint),
            Some(BigIntHandle(7))
        );
        assert!(Value::from_raw_bits_checked(0xfffe_0000_0000_0000).is_none());
        assert!(Value::from_raw_bits_checked(0xffff_0000_0000_0001).is_none());
    }

    #[test]
    fn arithmetic_ops_preserve_overflow_and_signed_zero() {
        let over = ops::add(Value::from_int32(i32::MAX), Value::from_int32(1)).unwrap();
        assert!(over.is_float());
        assert_eq!(over.as_number(), Some(2_147_483_648.0));

        let neg_mul_zero = ops::mul(Value::from_int32(-1), Value::from_int32(0)).unwrap();
        assert!(neg_mul_zero.is_neg_zero());

        let neg_rem_zero = ops::rem(Value::from_int32(-4), Value::from_int32(2)).unwrap();
        assert!(neg_rem_zero.is_neg_zero());

        let pos_rem_zero = ops::rem(Value::from_int32(0), Value::from_int32(-2)).unwrap();
        assert_eq!(pos_rem_zero.as_int32(), Some(0));

        let neg_zero = ops::neg(Value::from_int32(0)).unwrap();
        assert!(neg_zero.is_neg_zero());

        let neg_min = ops::neg(Value::from_int32(i32::MIN)).unwrap();
        assert_eq!(neg_min.as_number(), Some(2_147_483_648.0));

        let rem_min = ops::rem(Value::from_int32(i32::MIN), Value::from_int32(-1)).unwrap();
        assert_eq!(rem_min.as_number(), Some(-0.0));
        assert!(rem_min.is_neg_zero());

        assert_eq!(
            ops::div(Value::from_int32(1), Value::from_int32(0))
                .unwrap()
                .as_number(),
            Some(f64::INFINITY)
        );
        assert!(
            ops::div(Value::from_int32(0), Value::from_int32(0))
                .unwrap()
                .is_nan()
        );
        assert_eq!(ops::lt(Value::NAN, Value::from_int32(0)), Some(false));
        assert_eq!(ops::le(Value::from_int32(0), Value::NAN), Some(false));
    }

    #[test]
    fn to_bool_primitive_matches_ecmascript() {
        assert_eq!(Value::UNDEFINED.to_bool_primitive(), Some(false));
        assert_eq!(Value::NULL.to_bool_primitive(), Some(false));
        assert_eq!(Value::FALSE.to_bool_primitive(), Some(false));
        assert_eq!(Value::from_int32(0).to_bool_primitive(), Some(false));
        assert_eq!(Value::from_f64(-0.0).to_bool_primitive(), Some(false));
        assert_eq!(Value::NAN.to_bool_primitive(), Some(false));
        assert_eq!(Value::TRUE.to_bool_primitive(), Some(true));
        assert_eq!(Value::from_int32(1).to_bool_primitive(), Some(true));
        assert_eq!(
            Value::from_object(ObjectHandle(0)).to_bool_primitive(),
            Some(true)
        );
        assert_eq!(
            Value::from_string(StringHandle(0)).to_bool_primitive(),
            None
        );
    }
}
