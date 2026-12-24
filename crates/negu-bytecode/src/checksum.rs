//! Suma de verificación CRC-64/XZ (ECMA-182 reflejada) pura `#![no_std]`
//! para el contenedor binario `.nbc` (`ADR-0011`, especificación §09).

const POLY_REV: u64 = 0xC96C_5795_D787_0F42;

const fn make_table() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u64;
        let mut j = 0;
        while j < 8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ POLY_REV;
            } else {
                crc >>= 1;
            }
            j += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const TABLE: [u64; 256] = make_table();

/// Calcula CRC-64/XZ sobre `bytes`, tratando opcionalmente un rango
/// `[zero_start..zero_end)` como ceros (usado para el campo `checksum` de la
/// cabecera `.nbc`).
pub fn crc64_xz_with_zero_range(bytes: &[u8], zero_start: usize, zero_end: usize) -> u64 {
    let mut crc = !0u64;
    for (idx, &b) in bytes.iter().enumerate() {
        let byte = if idx >= zero_start && idx < zero_end {
            0
        } else {
            b
        };
        let lookup = ((crc ^ byte as u64) & 0xFF) as usize;
        crc = TABLE[lookup] ^ (crc >> 8);
    }
    !crc
}

pub fn crc64_xz(bytes: &[u8]) -> u64 {
    crc64_xz_with_zero_range(bytes, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_standard_crc64_xz_check_vector() {
        assert_eq!(crc64_xz(b"123456789"), 0x995D_C9BB_DF19_39FA);
    }
}
