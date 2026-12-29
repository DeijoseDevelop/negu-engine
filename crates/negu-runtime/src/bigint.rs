//! Aritmética de precisión arbitraria `BigInt` (`#![no_std]` + `alloc`,
//! `ADR-0022`). Representación signo-magnitud en base $2^{32}$ little-endian,
//! con cero canónico (`negative = false`, `digits = []`).

extern crate alloc;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Límite de bits permitido en operaciones que pueden crecer exponencialmente
/// (`shl`, `pow_u32`) para evitar pánicos por OOM (`ADR-0022`).
pub const MAX_BIGINT_BITS: u32 = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JsBigInt {
    negative: bool,
    digits: Vec<u32>,
}

impl JsBigInt {
    pub const fn zero() -> Self {
        Self {
            negative: false,
            digits: Vec::new(),
        }
    }

    pub fn from_i64(n: i64) -> Self {
        if n == 0 {
            return Self::zero();
        }
        let negative = n < 0;
        let mag = n.unsigned_abs();
        let mut digits = Vec::new();
        digits.push(mag as u32);
        let hi = (mag >> 32) as u32;
        if hi != 0 {
            digits.push(hi);
        }
        Self { negative, digits }
    }

    pub fn from_u64(mag: u64) -> Self {
        if mag == 0 {
            return Self::zero();
        }
        let mut digits = vec![mag as u32];
        let hi = (mag >> 32) as u32;
        if hi != 0 {
            digits.push(hi);
        }
        Self {
            negative: false,
            digits,
        }
    }

    pub fn to_u64_wrapping(&self) -> u64 {
        let u = self.as_uint_n(64);
        let lo = u.digits.first().copied().unwrap_or(0) as u64;
        let hi = u.digits.get(1).copied().unwrap_or(0) as u64;
        lo | (hi << 32)
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    pub fn hash_fnv1a(&self) -> u64 {
        self.digits
            .iter()
            .fold(0xcbf2_9ce4_8422_2325 ^ self.negative as u64, |h, &d| {
                (h ^ d as u64).wrapping_mul(0x0100_0000_01b3)
            })
    }

    pub fn is_negative(&self) -> bool {
        self.negative && !self.digits.is_empty()
    }

    pub fn byte_len(&self) -> usize {
        self.digits.len() * core::mem::size_of::<u32>()
    }

    fn normalize(&mut self) {
        while self.digits.last() == Some(&0) {
            self.digits.pop();
        }
        if self.digits.is_empty() {
            self.negative = false;
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        let mut s = raw.trim().trim_end_matches('n');
        if s.is_empty() {
            return Some(Self::zero());
        }
        let mut negative = false;
        if let Some(rest) = s.strip_prefix('-') {
            negative = true;
            s = rest;
        } else if let Some(rest) = s.strip_prefix('+') {
            s = rest;
        }
        let (radix, body) = if let Some(r) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            (16u32, r)
        } else if let Some(r) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
            (2u32, r)
        } else if let Some(r) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
            (8u32, r)
        } else {
            (10u32, s)
        };
        if body.is_empty() {
            return None;
        }
        let mut acc = Self::zero();
        for ch in body.chars() {
            if ch == '_' {
                continue;
            }
            let d = ch.to_digit(radix)?;
            acc = acc.mul_small(radix).add_small(d);
        }
        acc.negative = negative;
        acc.normalize();
        Some(acc)
    }

    fn mul_small(&self, m: u32) -> Self {
        if self.is_zero() || m == 0 {
            return Self::zero();
        }
        let mut out = Vec::with_capacity(self.digits.len() + 1);
        let mut carry = 0u64;
        for &d in &self.digits {
            let prod = (d as u64) * (m as u64) + carry;
            out.push(prod as u32);
            carry = prod >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        let mut res = Self {
            negative: self.negative,
            digits: out,
        };
        res.normalize();
        res
    }

    fn add_small(&self, a: u32) -> Self {
        let mut out = self.digits.clone();
        let mut carry = a as u64;
        let mut i = 0;
        while carry != 0 {
            if i == out.len() {
                out.push(carry as u32);
                break;
            }
            let sum = out[i] as u64 + carry;
            out[i] = sum as u32;
            carry = sum >> 32;
            i += 1;
        }
        let mut res = Self {
            negative: self.negative,
            digits: out,
        };
        res.normalize();
        res
    }

    fn div_rem_small(digits: &[u32], d: u32) -> (Vec<u32>, u32) {
        let mut q = vec![0u32; digits.len()];
        let mut rem = 0u64;
        for i in (0..digits.len()).rev() {
            let cur = (rem << 32) | (digits[i] as u64);
            q[i] = (cur / d as u64) as u32;
            rem = cur % d as u64;
        }
        while q.last() == Some(&0) {
            q.pop();
        }
        (q, rem as u32)
    }

    pub fn to_string_radix(&self, radix: u32) -> String {
        if !(2..=36).contains(&radix) {
            return String::from("0");
        }
        if self.is_zero() {
            return String::from("0");
        }
        const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let mut cur = self.digits.clone();
        let mut rev = Vec::new();
        while !cur.is_empty() {
            let (q, r) = Self::div_rem_small(&cur, radix);
            rev.push(DIGITS[r as usize] as char);
            cur = q;
        }
        let mut out = String::with_capacity(rev.len() + usize::from(self.negative));
        if self.negative {
            out.push('-');
        }
        for ch in rev.into_iter().rev() {
            out.push(ch);
        }
        out
    }

    pub fn bit_len(&self) -> u64 {
        let Some(&top) = self.digits.last() else {
            return 0;
        };
        let high_bits = (u32::BITS - top.leading_zeros()) as u64;
        ((self.digits.len() - 1) as u64) * 32 + high_bits
    }

    pub fn to_i64_saturating(&self) -> i64 {
        let lo = self.digits.first().copied().unwrap_or(0) as u64;
        let hi = self.digits.get(1).copied().unwrap_or(0) as u64;
        let mag = (hi << 32) | lo;
        if self.digits.len() > 2 {
            return if self.negative { i64::MIN } else { i64::MAX };
        }
        if self.negative {
            if mag > (i64::MAX as u64) {
                i64::MIN
            } else {
                -(mag as i64)
            }
        } else {
            mag.min(i64::MAX as u64) as i64
        }
    }

    pub fn to_f64_lossy(&self) -> f64 {
        let mut acc = 0.0f64;
        for &d in self.digits.iter().rev() {
            acc = acc * 4_294_967_296.0 + (d as f64);
        }
        if self.negative { -acc } else { acc }
    }

    fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
        if a.len() != b.len() {
            return a.len().cmp(&b.len());
        }
        for i in (0..a.len()).rev() {
            if a[i] != b[i] {
                return a[i].cmp(&b[i]);
            }
        }
        Ordering::Equal
    }

    pub fn cmp_val(&self, other: &Self) -> Ordering {
        match (self.is_negative(), other.is_negative()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Self::cmp_mag(&self.digits, &other.digits),
            (true, true) => Self::cmp_mag(&other.digits, &self.digits),
        }
    }

    fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let n = a.len().max(b.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let av = a.get(i).copied().unwrap_or(0) as u64;
            let bv = b.get(i).copied().unwrap_or(0) as u64;
            let s = av + bv + carry;
            out.push(s as u32);
            carry = s >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        out
    }

    fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        // Precondición: a >= b
        let mut out = Vec::with_capacity(a.len());
        let mut borrow = 0i64;
        for (i, &av_u32) in a.iter().enumerate() {
            let av = av_u32 as i64;
            let bv = b.get(i).copied().unwrap_or(0) as i64;
            let mut d = av - bv - borrow;
            if d < 0 {
                d += 1i64 << 32;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(d as u32);
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    pub fn neg(&self) -> Self {
        if self.is_zero() {
            Self::zero()
        } else {
            Self {
                negative: !self.negative,
                digits: self.digits.clone(),
            }
        }
    }

    pub fn add(&self, other: &Self) -> Self {
        let mut res = if self.negative == other.negative {
            Self {
                negative: self.negative,
                digits: Self::add_mag(&self.digits, &other.digits),
            }
        } else {
            match Self::cmp_mag(&self.digits, &other.digits) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => Self {
                    negative: self.negative,
                    digits: Self::sub_mag(&self.digits, &other.digits),
                },
                Ordering::Less => Self {
                    negative: other.negative,
                    digits: Self::sub_mag(&other.digits, &self.digits),
                },
            }
        };
        res.normalize();
        res
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.neg())
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut out = vec![0u32; self.digits.len() + other.digits.len()];
        for (i, &a) in self.digits.iter().enumerate() {
            let mut carry = 0u64;
            for (j, &b) in other.digits.iter().enumerate() {
                let prod = (a as u64) * (b as u64) + (out[i + j] as u64) + carry;
                out[i + j] = prod as u32;
                carry = prod >> 32;
            }
            out[i + other.digits.len()] = out[i + other.digits.len()].wrapping_add(carry as u32);
        }
        let mut res = Self {
            negative: self.negative != other.negative,
            digits: out,
        };
        res.normalize();
        res
    }

    fn shl_1_bit(digits: &mut Vec<u32>, bit: u32) {
        let mut carry = bit;
        for d in digits.iter_mut() {
            let next_carry = *d >> 31;
            *d = (*d << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 {
            digits.push(carry);
        }
    }

    pub fn div_rem(&self, other: &Self) -> Option<(Self, Self)> {
        if other.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some((Self::zero(), Self::zero()));
        }
        match Self::cmp_mag(&self.digits, &other.digits) {
            Ordering::Less => return Some((Self::zero(), self.clone())),
            Ordering::Equal => {
                let q = Self {
                    negative: self.negative != other.negative,
                    digits: vec![1],
                };
                return Some((q, Self::zero()));
            }
            Ordering::Greater => {}
        }
        let mut q = vec![0u32; self.digits.len()];
        let mut r: Vec<u32> = Vec::new();
        for limb in (0..self.digits.len()).rev() {
            for b in (0..32).rev() {
                let bit = (self.digits[limb] >> b) & 1;
                Self::shl_1_bit(&mut r, bit);
                if Self::cmp_mag(&r, &other.digits) != Ordering::Less {
                    r = Self::sub_mag(&r, &other.digits);
                    q[limb] |= 1 << b;
                }
            }
        }
        let mut quot = Self {
            negative: self.negative != other.negative,
            digits: q,
        };
        let mut rem = Self {
            negative: self.negative,
            digits: r,
        };
        quot.normalize();
        rem.normalize();
        Some((quot, rem))
    }

    pub fn pow_u32(&self, mut exp: u32) -> Option<Self> {
        if exp == 0 {
            return Some(Self::from_i64(1));
        }
        if self.is_zero() {
            return Some(Self::zero());
        }
        let bl = self.bit_len();
        if bl > 1 && bl.saturating_mul(exp as u64) > (MAX_BIGINT_BITS as u64) {
            return None;
        }
        let mut base = self.clone();
        let mut acc = Self::from_i64(1);
        while exp > 0 {
            if (exp & 1) != 0 {
                acc = acc.mul(&base);
                if acc.bit_len() > MAX_BIGINT_BITS as u64 {
                    return None;
                }
            }
            exp >>= 1;
            if exp > 0 {
                base = base.mul(&base);
                if base.bit_len() > MAX_BIGINT_BITS as u64 {
                    return None;
                }
            }
        }
        Some(acc)
    }

    fn to_twos_comp(&self, limbs: usize) -> Vec<u32> {
        let mut out = vec![0u32; limbs];
        for (i, d) in out.iter_mut().enumerate() {
            *d = self.digits.get(i).copied().unwrap_or(0);
        }
        if self.is_negative() {
            for d in &mut out {
                *d = !*d;
            }
            let mut carry = 1u64;
            for d in &mut out {
                let s = *d as u64 + carry;
                *d = s as u32;
                carry = s >> 32;
                if carry == 0 {
                    break;
                }
            }
        }
        out
    }

    fn from_twos_comp(mut raw: Vec<u32>) -> Self {
        let negative = raw.last().is_some_and(|&d| (d & 0x8000_0000) != 0);
        if negative {
            for d in &mut raw {
                *d = !*d;
            }
            let mut carry = 1u64;
            for d in &mut raw {
                let s = *d as u64 + carry;
                *d = s as u32;
                carry = s >> 32;
                if carry == 0 {
                    break;
                }
            }
        }
        let mut res = Self {
            negative,
            digits: raw,
        };
        res.normalize();
        res
    }

    pub fn bit_and(&self, other: &Self) -> Self {
        let limbs = self.digits.len().max(other.digits.len()) + 1;
        let a = self.to_twos_comp(limbs);
        let b = other.to_twos_comp(limbs);
        Self::from_twos_comp(a.into_iter().zip(b).map(|(x, y)| x & y).collect())
    }

    pub fn bit_or(&self, other: &Self) -> Self {
        let limbs = self.digits.len().max(other.digits.len()) + 1;
        let a = self.to_twos_comp(limbs);
        let b = other.to_twos_comp(limbs);
        Self::from_twos_comp(a.into_iter().zip(b).map(|(x, y)| x | y).collect())
    }

    pub fn bit_xor(&self, other: &Self) -> Self {
        let limbs = self.digits.len().max(other.digits.len()) + 1;
        let a = self.to_twos_comp(limbs);
        let b = other.to_twos_comp(limbs);
        Self::from_twos_comp(a.into_iter().zip(b).map(|(x, y)| x ^ y).collect())
    }

    pub fn bit_not(&self) -> Self {
        // ~x === -(x + 1) en complemento a dos
        self.add(&Self::from_i64(1)).neg()
    }

    pub fn shl(&self, bits: u32) -> Option<Self> {
        if self.is_zero() || bits == 0 {
            return Some(self.clone());
        }
        if self.bit_len().saturating_add(bits as u64) > MAX_BIGINT_BITS as u64 {
            return None;
        }
        let word_shift = (bits / 32) as usize;
        let bit_shift = bits % 32;
        let mut out = vec![0u32; word_shift];
        let mut carry = 0u32;
        for &d in &self.digits {
            if bit_shift == 0 {
                out.push(d);
            } else {
                out.push((d << bit_shift) | carry);
                carry = d >> (32 - bit_shift);
            }
        }
        if carry != 0 {
            out.push(carry);
        }
        let mut res = Self {
            negative: self.negative,
            digits: out,
        };
        res.normalize();
        Some(res)
    }

    pub fn shr(&self, bits: u32) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let total_bits = (self.digits.len() as u64) * 32;
        if (bits as u64) >= total_bits {
            return if self.negative {
                Self::from_i64(-1)
            } else {
                Self::zero()
            };
        }
        let word_shift = (bits / 32) as usize;
        let bit_shift = bits % 32;
        let mut discarded_nonzero = self.digits[..word_shift].iter().any(|&d| d != 0);
        if bit_shift != 0 {
            let mask = (1u32 << bit_shift) - 1;
            if (self.digits[word_shift] & mask) != 0 {
                discarded_nonzero = true;
            }
        }
        let mut out = Vec::with_capacity(self.digits.len() - word_shift);
        for i in word_shift..self.digits.len() {
            let lo = self.digits[i] >> bit_shift;
            let hi = if bit_shift == 0 {
                0
            } else {
                self.digits
                    .get(i + 1)
                    .map_or(0, |&next| next << (32 - bit_shift))
            };
            out.push(lo | hi);
        }
        let mut res = Self {
            negative: self.negative,
            digits: out,
        };
        res.normalize();
        if self.negative && discarded_nonzero {
            res.sub(&Self::from_i64(1))
        } else {
            res
        }
    }

    pub fn as_uint_n(&self, bits: u32) -> Self {
        if bits == 0 {
            return Self::zero();
        }
        let limbs = (bits as usize).div_ceil(32);
        let mut raw = self.to_twos_comp(limbs);
        let rem = bits % 32;
        if rem != 0
            && let Some(last) = raw.last_mut()
        {
            *last &= (1u32 << rem) - 1;
        }
        let mut res = Self {
            negative: false,
            digits: raw,
        };
        res.normalize();
        res
    }

    pub fn as_int_n(&self, bits: u32) -> Self {
        if bits == 0 {
            return Self::zero();
        }
        let u = self.as_uint_n(bits);
        let Some(half) = Self::from_i64(1).shl(bits - 1) else {
            return u;
        };
        if u.cmp_val(&half) != Ordering::Less {
            if let Some(full) = Self::from_i64(1).shl(bits) {
                u.sub(&full)
            } else {
                u
            }
        } else {
            u
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_int_arithmetic_and_bitwise() {
        let a = JsBigInt::parse_str("123456789012345678901234567890n").unwrap();
        let b = JsBigInt::parse_str("987654321098765432109876543210n").unwrap();
        let sum = a.add(&b);
        assert_eq!(sum.to_string_radix(10), "1111111110111111111011111111100");
        let (q, r) = b.div_rem(&a).unwrap();
        assert_eq!(q.to_string_radix(10), "8");
        assert_eq!(r.to_string_radix(10), "9000000000900000000090");
        assert_eq!(
            JsBigInt::parse_str("0xffn").unwrap().to_string_radix(10),
            "255"
        );
        assert_eq!(
            JsBigInt::from_i64(-1).as_uint_n(8).to_string_radix(10),
            "255"
        );
        assert_eq!(
            JsBigInt::from_i64(128).as_int_n(8).to_string_radix(10),
            "-128"
        );
        assert_eq!(JsBigInt::from_i64(5).bit_not().to_string_radix(10), "-6");
        assert_eq!(JsBigInt::from_i64(1).shl(MAX_BIGINT_BITS), None);
        assert_eq!(JsBigInt::from_i64(-5).shr(1).to_string_radix(10), "-3");
        assert_eq!(JsBigInt::from_i64(-1).shr(500).to_string_radix(10), "-1");
        assert_eq!(JsBigInt::from_i64(5).shr(500).to_string_radix(10), "0");
    }
}
