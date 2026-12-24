//! Representación interna de strings `JsString` dual Latin-1 / UTF-16 plana
//! (`ADR-0008`, especificación §15).
//!
//! - Cadenas ASCII/Latin-1 (`0x00..=0xFF`): `1 B/unidad`, indexación `O(1)`.
//! - Cadenas con algún punto de código `> 0xFF` (incluidos *lone surrogates*
//!   `0xD800..=0xDFFF`): `Vec<u16>`, indexación `O(1)`.
//! - Cero `unsafe`, `#![no_std]` + `alloc`.

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::fmt;

use crate::atom::fnv1a_bytes;

#[derive(Clone, Debug)]
pub enum JsString {
    Latin1(Vec<u8>),
    Utf16(Vec<u16>),
}

impl Default for JsString {
    fn default() -> Self {
        Self::empty()
    }
}

impl JsString {
    pub const fn empty() -> Self {
        Self::Latin1(Vec::new())
    }

    pub fn from_utf8(text: &str) -> Self {
        if text.is_ascii() {
            return Self::Latin1(text.as_bytes().to_vec());
        }
        let mut all_latin1 = true;
        for ch in text.chars() {
            if (ch as u32) > 0xFF {
                all_latin1 = false;
                break;
            }
        }
        if all_latin1 {
            Self::Latin1(text.chars().map(|ch| ch as u32 as u8).collect())
        } else {
            Self::Utf16(text.encode_utf16().collect())
        }
    }

    pub fn from_latin1(bytes: Vec<u8>) -> Self {
        Self::Latin1(bytes)
    }

    pub fn from_utf16(units: &[u16]) -> Self {
        if units.iter().all(|&u| u <= 0xFF) {
            Self::Latin1(units.iter().map(|&u| u as u8).collect())
        } else {
            Self::Utf16(units.to_vec())
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        match self {
            Self::Latin1(b) => b.len(),
            Self::Utf16(u) => u.len(),
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn byte_len(&self) -> usize {
        match self {
            Self::Latin1(b) => b.len(),
            Self::Utf16(u) => u.len() * 2,
        }
    }

    #[inline]
    pub fn is_latin1(&self) -> bool {
        matches!(self, Self::Latin1(_))
    }

    #[inline]
    pub fn char_code_at(&self, index: usize) -> Option<u16> {
        match self {
            Self::Latin1(b) => b.get(index).map(|&c| c as u16),
            Self::Utf16(u) => u.get(index).copied(),
        }
    }

    pub fn code_point_at(&self, index: usize) -> Option<u32> {
        let first = self.char_code_at(index)? as u32;
        if (0xD800..=0xDBFF).contains(&first)
            && let Some(second) = self.char_code_at(index + 1).map(|u| u as u32)
            && (0xDC00..=0xDFFF).contains(&second)
        {
            return Some(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00));
        }
        Some(first)
    }

    pub fn hash_fnv1a(&self) -> u64 {
        match self {
            Self::Latin1(b) => fnv1a_bytes(b),
            Self::Utf16(u) => {
                let mut hash = 0xcbf2_9ce4_8422_2325u64;
                for &unit in u {
                    hash ^= unit as u64;
                    hash = hash.wrapping_mul(0x0100_0000_01b3);
                }
                hash
            }
        }
    }

    /// Concatena `other` al final usando `try_reserve` para devolver `None`
    /// ante fallos de asignación en lugar de abortar.
    pub fn try_concat(a: &Self, b: &Self) -> Option<Self> {
        match (a, b) {
            (Self::Latin1(x), Self::Latin1(y)) => {
                let total = x.len().checked_add(y.len())?;
                let mut out = Vec::new();
                out.try_reserve(total).ok()?;
                out.extend_from_slice(x);
                out.extend_from_slice(y);
                Some(Self::Latin1(out))
            }
            _ => {
                let total = a.len().checked_add(b.len())?;
                let mut out = Vec::new();
                out.try_reserve(total).ok()?;
                for i in 0..a.len() {
                    if let Some(u) = a.char_code_at(i) {
                        out.push(u);
                    }
                }
                for i in 0..b.len() {
                    if let Some(u) = b.char_code_at(i) {
                        out.push(u);
                    }
                }
                Some(Self::Utf16(out))
            }
        }
    }

    /// Subcadena por unidades de código UTF-16 (`[start, end)` acotado).
    pub fn slice_utf16(&self, start: usize, end: usize) -> Self {
        let len = self.len();
        let s = start.min(len);
        let e = end.min(len);
        if s >= e {
            return Self::empty();
        }
        match self {
            Self::Latin1(b) => Self::Latin1(b[s..e].to_vec()),
            Self::Utf16(u) => Self::from_utf16(&u[s..e]),
        }
    }

    /// Búsqueda de subcadena por unidades de código UTF-16 desde `from`.
    pub fn index_of(&self, needle: &Self, from: usize) -> Option<usize> {
        let hlen = self.len();
        let nlen = needle.len();
        let start = from.min(hlen);
        if nlen == 0 {
            return Some(start);
        }
        if nlen > hlen.saturating_sub(start) {
            return None;
        }
        let limit = hlen - nlen;
        'outer: for i in start..=limit {
            for j in 0..nlen {
                if self.char_code_at(i + j) != needle.char_code_at(j) {
                    continue 'outer;
                }
            }
            return Some(i);
        }
        None
    }

    pub fn starts_with(&self, prefix: &Self) -> bool {
        if prefix.len() > self.len() {
            return false;
        }
        (0..prefix.len()).all(|i| self.char_code_at(i) == prefix.char_code_at(i))
    }

    pub fn ends_with(&self, suffix: &Self) -> bool {
        if suffix.len() > self.len() {
            return false;
        }
        let offset = self.len() - suffix.len();
        (0..suffix.len()).all(|i| self.char_code_at(offset + i) == suffix.char_code_at(i))
    }

    /// Comparación lexicográfica por unidades de código UTF-16 (ECMA-262).
    pub fn cmp_utf16(&self, other: &Self) -> Ordering {
        let min_len = self.len().min(other.len());
        for i in 0..min_len {
            let a = self.char_code_at(i).unwrap_or(0);
            let b = other.char_code_at(i).unwrap_or(0);
            if a != b {
                return a.cmp(&b);
            }
        }
        self.len().cmp(&other.len())
    }

    /// Convierte a `String` UTF-8 reemplazando *lone surrogates* por U+FFFD.
    pub fn to_utf8_lossy(&self) -> String {
        match self {
            Self::Latin1(b) => {
                if b.is_ascii() {
                    String::from_utf8(b.clone()).unwrap_or_default()
                } else {
                    b.iter().map(|&c| c as char).collect()
                }
            }
            Self::Utf16(u) => String::from_utf16_lossy(u),
        }
    }

    pub fn to_utf16_vec(&self) -> Vec<u16> {
        match self {
            Self::Latin1(b) => b.iter().map(|&c| c as u16).collect(),
            Self::Utf16(u) => u.clone(),
        }
    }

    pub fn eq_str(&self, text: &str) -> bool {
        match self {
            Self::Latin1(b) if text.is_ascii() => b.as_slice() == text.as_bytes(),
            _ => *self == Self::from_utf8(text),
        }
    }
}

impl PartialEq for JsString {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        match (self, other) {
            (Self::Latin1(a), Self::Latin1(b)) => a == b,
            (Self::Utf16(a), Self::Utf16(b)) => a == b,
            _ => (0..self.len()).all(|i| self.char_code_at(i) == other.char_code_at(i)),
        }
    }
}

impl Eq for JsString {}

impl fmt::Display for JsString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_utf8_lossy())
    }
}

/// Formateo base de números IEEE 754 conforme a ECMA-262 `Number::toString`.
pub fn format_number_js(n: f64) -> String {
    if n.is_nan() {
        return String::from("NaN");
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            String::from("-Infinity")
        } else {
            String::from("Infinity")
        };
    }
    if n == 0.0 {
        return String::from("0");
    }
    let abs = n.abs();
    if !(1e-6..1e21).contains(&abs) {
        let s = alloc::format!("{n:e}");
        // Rust emite `1e21` / `1e-7`; ECMA-262 exige `1e+21` para exponente positivo.
        if let Some((mant, exp)) = s.split_once('e') {
            if exp.starts_with('-') {
                return alloc::format!("{mant}e{exp}");
            }
            return alloc::format!("{mant}e+{exp}");
        }
        return s;
    }
    alloc::format!("{n}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_latin1_utf16_surrogates_and_equality() {
        let ascii = JsString::from_utf8("hello");
        assert!(ascii.is_latin1());
        assert_eq!(ascii.len(), 5);
        assert_eq!(ascii.byte_len(), 5);
        assert!(ascii.eq_str("hello"));

        let lat = JsString::from_utf8("café");
        assert!(lat.is_latin1());
        assert_eq!(lat.len(), 4);
        assert_eq!(lat.char_code_at(3), Some(0x00E9));

        let emoji = JsString::from_utf8("😀");
        assert!(!emoji.is_latin1());
        assert_eq!(emoji.len(), 2);
        assert_eq!(emoji.code_point_at(0), Some(0x1F600));
        assert_eq!(emoji.to_utf8_lossy(), "😀");

        let lone = JsString::from_utf16(&[0xD800, b'a' as u16]);
        assert!(!lone.is_latin1());
        assert_eq!(lone.char_code_at(0), Some(0xD800));
        assert_eq!(lone.code_point_at(0), Some(0xD800));
        assert_eq!(lone.to_utf8_lossy(), "\u{FFFD}a");
    }

    #[test]
    fn concat_slice_index_and_compare() {
        let a = JsString::from_utf8("hola ");
        let b = JsString::from_utf8("mundo");
        let ab = JsString::try_concat(&a, &b).unwrap();
        assert!(ab.eq_str("hola mundo"));
        assert!(ab.slice_utf16(5, 10).eq_str("mundo"));
        assert_eq!(ab.index_of(&JsString::from_utf8("mun"), 0), Some(5));
        assert!(ab.starts_with(&JsString::from_utf8("hola")));
        assert!(ab.ends_with(&JsString::from_utf8("mundo")));
        assert_eq!(
            JsString::from_utf8("a").cmp_utf16(&JsString::from_utf8("b")),
            Ordering::Less
        );
    }

    #[test]
    fn format_number_js_handles_special_values_and_exponents() {
        assert_eq!(format_number_js(-0.0), "0");
        assert_eq!(format_number_js(0.0), "0");
        assert_eq!(format_number_js(f64::NAN), "NaN");
        assert_eq!(format_number_js(f64::INFINITY), "Infinity");
        assert_eq!(format_number_js(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(format_number_js(1e21), "1e+21");
        assert_eq!(format_number_js(1e-7), "1e-7");
        assert_eq!(format_number_js(42.0), "42");
    }
}
