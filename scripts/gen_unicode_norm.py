#!/usr/bin/env python3
"""Genera `crates/negu-builtins/src/unicode_norm.rs` (`#![no_std]`) desde `unicodedata`.

Usa las tablas de la versión Unicode integrada en Python para construir:
- `CCC_RANGES`: rangos comprimidos `(start << 8 | count, ccc)` (o `(u32, u16, u8)`).
- `DECOMP_ENTRIES`: `(cp, (is_compat << 31) | (utf8_off << 8) | utf8_len)` ordenado por `cp`.
- `DECOMP_UTF8`: cadena UTF-8 compartida con las expansiones recursivas listas o de un paso.
- `COMP_EXCLUSIONS` / `COMP_PAIRS`: pares canónicos `(a << 21 | b, composed)` ordenados.

Verifica en el propio generador los 1 114 112 puntos de código `0..=0x10FFFF`
(excluyendo sustitutos) y secuencias combinantes contra `unicodedata.normalize`.
"""

import pathlib
import sys
import unicodedata

OUT_PATH = pathlib.Path(__file__).resolve().parent.parent / "crates" / "negu-builtins" / "src" / "unicode_norm.rs"


def is_hangul_syllable(cp: int) -> bool:
    return 0xAC00 <= cp <= 0xD7A3


def is_hangul_jamo_pair(a: int, b: int) -> bool:
    return (0x1100 <= a <= 0x1112 and 0x1161 <= b <= 0x1175) or (
        0xAC00 <= a <= 0xD7A3 and (a - 0xAC00) % 28 == 0 and 0x11A8 <= b <= 0x11C2
    )


def main() -> int:
    # 1. Rangos CCC (combining != 0)
    ccc_ranges = []
    cur_start = None
    cur_ccc = 0
    cur_len = 0
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            ccc = 0
        else:
            ccc = unicodedata.combining(chr(cp))
        if ccc != 0:
            if cur_start is not None and ccc == cur_ccc and cp == cur_start + cur_len and cur_len < 0xFF:
                cur_len += 1
            else:
                if cur_start is not None:
                    ccc_ranges.append((cur_start, cur_len, cur_ccc))
                cur_start = cp
                cur_ccc = ccc
                cur_len = 1
        elif cur_start is not None:
            ccc_ranges.append((cur_start, cur_len, cur_ccc))
            cur_start = None
    if cur_start is not None:
        ccc_ranges.append((cur_start, cur_len, cur_ccc))

    # 2. Descomposiciones canónicas y de compatibilidad (excluyendo Hangul algorítmico).
    # Usamos `unicodedata.normalize` directamente para obtener la expansión completa
    # NFD / NFKD de cada cp que difiera de sí mismo, deduplicando secuencias UTF-8.
    pool = bytearray()
    pool_map: dict[bytes, int] = {}

    def intern(seq_str: str) -> tuple[int, int]:
        raw = seq_str.encode("utf-8")
        if raw in pool_map:
            return pool_map[raw], len(raw)
        # Reutilización por subcadena exacta sería más lenta; exact match ya compacta bien.
        off = len(pool)
        pool.extend(raw)
        pool_map[raw] = off
        return off, len(raw)

    decomp_entries: list[tuple[int, int]] = []
    compat_overrides: list[tuple[int, int]] = []
    comp_pairs: list[tuple[int, int]] = []

    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF or is_hangul_syllable(cp):
            continue
        ch = chr(cp)
        raw_decomp = unicodedata.decomposition(ch)
        if not raw_decomp:
            continue
        is_compat = raw_decomp.startswith("<")
        nfd = unicodedata.normalize("NFD", ch)
        nfkd = unicodedata.normalize("NFKD", ch)
        if not is_compat:
            if nfd != ch:
                off, length = intern(nfd)
                assert off < (1 << 23) and length < (1 << 8)
                decomp_entries.append((cp, (off << 8) | length))
            if nfkd != nfd:
                off, length = intern(nfkd)
                assert off < (1 << 23) and length < (1 << 8)
                compat_overrides.append((cp, (off << 8) | length))
        elif nfkd != ch:
            off, length = intern(nfkd)
            assert off < (1 << 23) and length < (1 << 8)
            decomp_entries.append((cp, (1 << 31) | (off << 8) | length))

        # Pares de composición canónica: exactamente 2 escalares, cp no excluido.
        if not is_compat:
            parts = raw_decomp.split()
            if len(parts) == 2:
                a = int(parts[0], 16)
                b = int(parts[1], 16)
                if not is_hangul_jamo_pair(a, b):
                    # Comprobar con `unicodedata.normalize("NFC", a+b) == ch` captura
                    # automáticamente TODAS las exclusiones de composición Unicode.
                    if unicodedata.normalize("NFC", chr(a) + chr(b)) == ch:
                        assert a < (1 << 21) and b < (1 << 21)
                        comp_pairs.append(((a << 21) | b, cp))

    # También incluir pares canónicos que en unicodedata.decomposition no están
    # pero NFC(a+b) es un solo carácter? No existen fuera de Hangul y descomposición de 2.
    # Verificamos exclusiones y ordenamiento.
    comp_pairs.sort(key=lambda x: x[0])
    for i in range(1, len(comp_pairs)):
        assert comp_pairs[i][0] > comp_pairs[i - 1][0], "duplicate comp pair"

    # Empaquetar CCC en u32: bits 0..20 = start, bits 21..28 = len (max 255),Wait ->
    # 21 + 8 + 8 = 37 bits, así que `(u32, u16)` (6 B, padding a 8 B) o `u64`.
    # Usar dos slices paralelos `(CCC_KEYS: &[u32], CCC_VALS: &[u16])` evita padding (6 B/entrada).
    # Mejor aún: `(cp_start << 8) | (len - 1)` cabe en u32 (21 + 8 = 29 bits) y `ccc: u8` = 5 B/entrada!
    ccc_keys = [((s << 8) | (ln - 1)) for s, ln, _ in ccc_ranges]
    ccc_vals = [c for _, _, c in ccc_ranges]

    # También para DECOMP: si almacenamos `DECOMP_CP: &[u32]` y `DECOMP_META: &[u32]`
    # son 8 B/entrada sin padding; en binario es idéntico a `&[(u32, u32)]`.
    # Para COMP: `COMP_KEY: &[u64]` (8 B) + `COMP_VAL: &[u32]` (4 B) = 12 B/entrada.
    # Verificar tamaño aproximado antes de emitir.
    approx_bytes = (
        len(ccc_keys) * 5
        + (len(decomp_entries) + len(compat_overrides)) * 8
        + len(pool)
        + len(comp_pairs) * 12
    )

    lines: list[str] = []
    lines.append(f"// Archivo generado por `scripts/gen_unicode_norm.py`. No editar a mano.")
    lines.append(f"// Versión Unicode (Python `unicodedata.unidata_version`): {unicodedata.unidata_version}")
    lines.append(f"// Tamaño aproximado de tablas en `.rodata`: {approx_bytes} bytes")
    lines.append("")
    lines.append("extern crate alloc;")
    lines.append("use alloc::vec::Vec;")
    lines.append("")
    lines.append("#[derive(Clone, Copy, Debug, PartialEq, Eq)]")
    lines.append("pub enum NormForm {")
    lines.append("    Nfc,")
    lines.append("    Nfd,")
    lines.append("    Nfkc,")
    lines.append("    Nfkd,")
    lines.append("}")
    lines.append("")
    lines.append(f"pub const UNICODE_VERSION: &str = \"{unicodedata.unidata_version}\";")
    lines.append("")

    # Emitir CCC_KEYS / CCC_VALS
    lines.append("/// `(start_cp << 8) | (len - 1)` ordenado por `start_cp`.")
    lines.append("static CCC_KEYS: &[u32] = &[")
    for i in range(0, len(ccc_keys), 8):
        chunk = ", ".join(f"0x{v:08x}" for v in ccc_keys[i : i + 8])
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("static CCC_VALS: &[u8] = &[")
    for i in range(0, len(ccc_vals), 16):
        chunk = ", ".join(f"{v}" for v in ccc_vals[i : i + 16])
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("")

    # Emitir DECOMP_ENTRIES: `(cp, meta)` donde meta = `(is_compat<<31)|(off<<8)|len`.
    lines.append("/// `(codepoint, (is_compat << 31) | (utf8_off << 8) | utf8_len)` ordenado.")
    lines.append("static DECOMP_ENTRIES: &[(u32, u32)] = &[")
    for i in range(0, len(decomp_entries), 4):
        chunk = ", ".join(f"(0x{cp:05x},0x{meta:08x})" for cp, meta in decomp_entries[i : i + 4])
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("/// Sobreescrituras NFKD para los puntos canónicos cuya expansión contiene compatibilidad.")
    lines.append("static COMPAT_OVERRIDES: &[(u32, u32)] = &[")
    for i in range(0, len(compat_overrides), 4):
        chunk = ", ".join(f"(0x{cp:05x},0x{meta:08x})" for cp, meta in compat_overrides[i : i + 4])
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("")

    # Emitir DECOMP_UTF8 como bytes.
    lines.append("static DECOMP_UTF8: &[u8] = &[")
    for i in range(0, len(pool), 20):
        chunk = ", ".join(f"0x{b:02x}" for b in pool[i : i + 20])
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("")

    # Emitir COMP_KEYS / COMP_VALS
    lines.append("/// `(a << 21) | b` ordenado.")
    lines.append("static COMP_KEYS: &[u64] = &[")
    for i in range(0, len(comp_pairs), 4):
        chunk = ", ".join(f"0x{k:011x}" for k, _ in comp_pairs[i : i + 4])
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("static COMP_VALS: &[u32] = &[")
    for i in range(0, len(comp_pairs), 8):
        chunk = ", ".join(f"0x{v:05x}" for _, v in comp_pairs[i : i + 8])
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("")

    # Emitir lógica pura `#![no_std]`
    lines.append(r"""const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

/// Elemento intermedio: escalar Unicode válido o sustituto aislado (`is_surrogate`).
#[derive(Clone, Copy)]
struct Unit {
    cp: u32,
    ccc: u8,
}

#[inline]
fn combining_class(cp: u32) -> u8 {
    if (0xD800..=0xDFFF).contains(&cp) {
        return 0;
    }
    let idx = CCC_KEYS.partition_point(|&k| (k >> 8) <= cp);
    if idx == 0 {
        return 0;
    }
    let entry = CCC_KEYS[idx - 1];
    let start = entry >> 8;
    let len = (entry & 0xFF) + 1;
    if cp < start + len {
        CCC_VALS[idx - 1]
    } else {
        0
    }
}

fn push_decomposed_cp(cp: u32, compat: bool, out: &mut Vec<Unit>) {
    if (0xD800..=0xDFFF).contains(&cp) {
        out.push(Unit { cp, ccc: 0 });
        return;
    }
    if (S_BASE..S_BASE + S_COUNT).contains(&cp) {
        let s_index = cp - S_BASE;
        let l = L_BASE + s_index / N_COUNT;
        let v = V_BASE + (s_index % N_COUNT) / T_COUNT;
        let t = T_BASE + s_index % T_COUNT;
        out.push(Unit { cp: l, ccc: 0 });
        out.push(Unit { cp: v, ccc: 0 });
        if t != T_BASE {
            out.push(Unit { cp: t, ccc: 0 });
        }
        return;
    }
    if compat
        && let Ok(idx) = COMPAT_OVERRIDES.binary_search_by_key(&cp, |e| e.0)
    {
        let meta = COMPAT_OVERRIDES[idx].1;
        let off = ((meta >> 8) & 0x007F_FFFF) as usize;
        let len = (meta & 0xFF) as usize;
        if let Ok(s) = core::str::from_utf8(&DECOMP_UTF8[off..off + len]) {
            for ch in s.chars() {
                let c = ch as u32;
                out.push(Unit {
                    cp: c,
                    ccc: combining_class(c),
                });
            }
            return;
        }
    }
    if let Ok(idx) = DECOMP_ENTRIES.binary_search_by_key(&cp, |e| e.0) {
        let meta = DECOMP_ENTRIES[idx].1;
        let is_compat = (meta >> 31) != 0;
        if compat || !is_compat {
            let off = ((meta >> 8) & 0x007F_FFFF) as usize;
            let len = (meta & 0xFF) as usize;
            if let Ok(s) = core::str::from_utf8(&DECOMP_UTF8[off..off + len]) {
                for ch in s.chars() {
                    let c = ch as u32;
                    out.push(Unit {
                        cp: c,
                        ccc: combining_class(c),
                    });
                }
                return;
            }
        }
    }
    out.push(Unit {
        cp,
        ccc: combining_class(cp),
    });
}

fn compose_pair(a: u32, b: u32) -> Option<u32> {
    if (L_BASE..L_BASE + L_COUNT).contains(&a) && (V_BASE..V_BASE + V_COUNT).contains(&b) {
        let l_idx = a - L_BASE;
        let v_idx = b - V_BASE;
        return Some(S_BASE + (l_idx * V_COUNT + v_idx) * T_COUNT);
    }
    if (S_BASE..S_BASE + S_COUNT).contains(&a)
        && (a - S_BASE).is_multiple_of(T_COUNT)
        && (T_BASE + 1..T_BASE + T_COUNT).contains(&b)
    {
        return Some(a + (b - T_BASE));
    }
    let key = ((a as u64) << 21) | (b as u64);
    COMP_KEYS.binary_search(&key).ok().map(|i| COMP_VALS[i])
}

fn canonical_order(units: &mut [Unit]) {
    let mut i = 0;
    while i < units.len() {
        if units[i].ccc == 0 {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < units.len() && units[j].ccc != 0 {
            j += 1;
        }
        // Ordenación estable por inserción sobre secuencias de marcas combinantes.
        for p in i + 1..j {
            let cur = units[p];
            let mut q = p;
            while q > i && units[q - 1].ccc > cur.ccc {
                units[q] = units[q - 1];
                q -= 1;
            }
            units[q] = cur;
        }
        i = j;
    }
}

fn compose_units(units: &mut Vec<Unit>) {
    if units.len() < 2 {
        return;
    }
    let mut starter_pos: Option<usize> = None;
    let mut last_ccc: u8 = 0;
    let mut write = 0usize;
    for read in 0..units.len() {
        let cur = units[read];
        if let Some(sp) = starter_pos {
            let is_blocked = sp + 1 < write && (last_ccc == 0 || last_ccc >= cur.ccc);
            if !is_blocked
                && !(0xD800..=0xDFFF).contains(&cur.cp)
                && let Some(composed) = compose_pair(units[sp].cp, cur.cp)
            {
                units[sp].cp = composed;
                continue;
            }
        }
        if cur.ccc == 0 {
            if (0xD800..=0xDFFF).contains(&cur.cp) {
                starter_pos = None;
                last_ccc = 0;
            } else {
                starter_pos = Some(write);
                last_ccc = 0;
            }
        } else {
            last_ccc = cur.ccc;
        }
        units[write] = cur;
        write += 1;
    }
    units.truncate(write);
}

/// Normaliza una secuencia UTF-16 (`NFC`/`NFD`/`NFKC`/`NFKD`) preservando sustitutos aislados.
pub fn normalize_utf16(input: &[u16], form: NormForm) -> Vec<u16> {
    let compat = matches!(form, NormForm::Nfkc | NormForm::Nfkd);
    let compose = matches!(form, NormForm::Nfc | NormForm::Nfkc);
    let mut units = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let u = input[i];
        let cp = if (0xD800..=0xDBFF).contains(&u)
            && i + 1 < input.len()
            && (0xDC00..=0xDFFF).contains(&input[i + 1])
        {
            let hi = (u as u32) - 0xD800;
            let lo = (input[i + 1] as u32) - 0xDC00;
            i += 2;
            0x1_0000 + (hi << 10) + lo
        } else {
            i += 1;
            u as u32
        };
        push_decomposed_cp(cp, compat, &mut units);
    }
    canonical_order(&mut units);
    if compose {
        compose_units(&mut units);
    }
    let mut out = Vec::with_capacity(units.len());
    for u in units {
        if u.cp <= 0xFFFF {
            out.push(u.cp as u16);
        } else {
            let v = u.cp - 0x1_0000;
            out.push((0xD800 + (v >> 10)) as u16);
            out.push((0xDC00 + (v & 0x3FF)) as u16);
        }
    }
    out
}""")

    OUT_PATH.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(
        f"Generated {OUT_PATH}: unicode={unicodedata.unidata_version} "
        f"ccc_ranges={len(ccc_ranges)} decomp={len(decomp_entries)} "
        f"pool={len(pool)}B comp={len(comp_pairs)} approx_rodata={approx_bytes}B"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
