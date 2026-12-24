//! Experimento de Fase 2 (ADR-0008): codificación interna de strings.
//!
//! Compara:
//!   - Dual Latin-1 / UTF-16 (flat y con ropes/cons)
//!   - WTF-8 (flat y con ropes/cons)
//! en cuatro cargas deterministas:
//!   1. `concat_loop`: 100 000 concatenaciones `s += "ab"` + `charCodeAt` cada 97.
//!   2. `utf16_random_index`: 1 000 000 lecturas por índice UTF-16 (ASCII y mixto con emoji/lone surrogate).
//!   3. `intern_atoms`: internado y comparación de 50 000 nombres de propiedad estilo JS.
//!   4. `rust_utf8_roundtrip`: conversión a `String` UTF-8 (frontera host/FFI).
//!
//! Compilar: rustc --edition 2024 -C opt-level=3 -C codegen-units=1 \
//!             benchmarks/experiments/strings.rs -o /tmp/strings-exp
//! Ejecutar: /tmp/strings-exp [--rss-mode <dual_flat|dual_rope|wtf8_flat|wtf8_rope>]

use std::collections::HashMap;
use std::hint::black_box;
use std::time::Instant;

const RUNS: usize = 10;
const CONCAT_ITERS: usize = 100_000;
const INDEX_ITERS: usize = 1_000_000;
const INTERN_ITERS: usize = 50_000;

struct Stats {
    median_ms: f64,
    stdev_ms: f64,
    p95_ms: f64,
}

fn stats_ms(samples_ns: &[u128]) -> Stats {
    let mut ms: Vec<f64> = samples_ns.iter().map(|&ns| ns as f64 / 1e6).collect();
    ms.sort_by(f64::total_cmp);
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    let var = ms.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (ms.len() - 1).max(1) as f64;
    let pct = |p: f64| -> f64 {
        let idx = (ms.len() - 1) as f64 * p / 100.0;
        let lo = idx.floor() as usize;
        let hi = (lo + 1).min(ms.len() - 1);
        ms[lo] + (ms[hi] - ms[lo]) * (idx - lo as f64)
    };
    Stats {
        median_ms: pct(50.0),
        stdev_ms: var.sqrt(),
        p95_ms: pct(95.0),
    }
}

fn measure<F: FnMut() -> u64>(mut f: F) -> (Stats, u64) {
    let expected = f(); // warmup
    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let t0 = Instant::now();
        let out = black_box(f());
        let dt = t0.elapsed().as_nanos();
        assert_eq!(out, expected, "checksum divergente");
        samples.push(dt);
    }
    (stats_ms(&samples), expected)
}

fn xorshift64(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

// ------------------------------------------------------------ Dual Latin-1 / UTF-16
#[derive(Clone)]
enum DualStr {
    Latin1(Vec<u8>),
    Utf16(Vec<u16>),
}

impl DualStr {
    fn from_utf16(units: &[u16]) -> Self {
        if units.iter().all(|&u| u <= 0xff) {
            Self::Latin1(units.iter().map(|&u| u as u8).collect())
        } else {
            Self::Utf16(units.to_vec())
        }
    }

    fn utf16_len(&self) -> usize {
        match self {
            Self::Latin1(b) => b.len(),
            Self::Utf16(u) => u.len(),
        }
    }

    fn byte_len(&self) -> usize {
        match self {
            Self::Latin1(b) => b.len(),
            Self::Utf16(u) => u.len() * 2,
        }
    }

    #[inline]
    fn char_code_at(&self, idx: usize) -> u16 {
        match self {
            Self::Latin1(b) => b[idx] as u16,
            Self::Utf16(u) => u[idx],
        }
    }

    fn push_latin1(&mut self, bytes: &[u8]) {
        match self {
            Self::Latin1(b) => b.extend_from_slice(bytes),
            Self::Utf16(u) => u.extend(bytes.iter().map(|&c| c as u16)),
        }
    }

    fn to_utf8_lossy(&self) -> String {
        match self {
            Self::Latin1(b) => b.iter().map(|&c| c as char).collect(),
            Self::Utf16(u) => String::from_utf16_lossy(u),
        }
    }
}

// ------------------------------------------------------------ Dual Rope (pool)
enum RopeNode {
    Leaf(DualStr),
    Concat { left: usize, right: usize, len: usize },
}

struct DualRopePool {
    nodes: Vec<RopeNode>,
}

impl DualRopePool {
    fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    fn leaf(&mut self, s: DualStr) -> usize {
        let id = self.nodes.len();
        self.nodes.push(RopeNode::Leaf(s));
        id
    }

    fn len(&self, id: usize) -> usize {
        match &self.nodes[id] {
            RopeNode::Leaf(s) => s.utf16_len(),
            RopeNode::Concat { len, .. } => *len,
        }
    }

    fn concat(&mut self, left: usize, right: usize) -> usize {
        let len = self.len(left) + self.len(right);
        let id = self.nodes.len();
        self.nodes.push(RopeNode::Concat { left, right, len });
        id
    }

    fn flatten(&mut self, id: usize) -> usize {
        if matches!(self.nodes[id], RopeNode::Leaf(_)) {
            return id;
        }
        let total = self.len(id);
        let mut stack = vec![id];
        let mut out = Vec::with_capacity(total);
        while let Some(cur) = stack.pop() {
            match &self.nodes[cur] {
                RopeNode::Leaf(DualStr::Latin1(b)) => out.extend_from_slice(b),
                RopeNode::Leaf(DualStr::Utf16(_)) => unreachable!("solo Latin-1 en concat_loop"),
                RopeNode::Concat { left, right, .. } => {
                    stack.push(*right);
                    stack.push(*left);
                }
            }
        }
        self.nodes[id] = RopeNode::Leaf(DualStr::Latin1(out));
        id
    }

    fn char_code_at(&mut self, id: usize, idx: usize) -> u16 {
        let flat = self.flatten(id);
        match &self.nodes[flat] {
            RopeNode::Leaf(s) => s.char_code_at(idx),
            _ => unreachable!(),
        }
    }
}

// ------------------------------------------------------------ WTF-8 (simplificado para bench)
// Almacena bytes UTF-8 válidos + secuencias de 3 bytes para lone surrogates (0xED 0xA0..0xBF ...).
#[derive(Clone)]
struct Wtf8Str {
    bytes: Vec<u8>,
}

impl Wtf8Str {
    fn from_utf16(units: &[u16]) -> Self {
        let mut bytes = Vec::with_capacity(units.len());
        let mut i = 0;
        while i < units.len() {
            let u = units[i];
            if (0xD800..=0xDBFF).contains(&u) && i + 1 < units.len() && (0xDC00..=0xDFFF).contains(&units[i + 1]) {
                let cp = 0x10000 + (((u - 0xD800) as u32) << 10) + ((units[i + 1] - 0xDC00) as u32);
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(char::from_u32(cp).unwrap().encode_utf8(&mut buf).as_bytes());
                i += 2;
            } else if (0xD800..=0xDFFF).contains(&u) {
                // Codificación WTF-8 de lone surrogate (CESU-8 de 3 bytes).
                bytes.push(0xE0 | ((u >> 12) as u8));
                bytes.push(0x80 | (((u >> 6) & 0x3F) as u8));
                bytes.push(0x80 | ((u & 0x3F) as u8));
                i += 1;
            } else {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(char::from_u32(u as u32).unwrap().encode_utf8(&mut buf).as_bytes());
                i += 1;
            }
        }
        Self { bytes }
    }

    fn is_ascii(&self) -> bool {
        self.bytes.is_ascii()
    }

    fn push_bytes(&mut self, b: &[u8]) {
        self.bytes.extend_from_slice(b);
    }

    fn byte_len(&self) -> usize {
        self.bytes.len()
    }

    /// Acceso por índice UTF-16: O(1) si es ASCII, O(n) si contiene multibyte.
    fn char_code_at_utf16(&self, target: usize) -> u16 {
        if self.bytes.len() == self.count_utf16() {
            return self.bytes[target] as u16;
        }
        let mut idx = 0usize;
        let mut i = 0usize;
        let b = &self.bytes;
        while i < b.len() {
            let lead = b[i];
            if lead < 0x80 {
                if idx == target {
                    return lead as u16;
                }
                idx += 1;
                i += 1;
            } else if (lead & 0xE0) == 0xC0 {
                let cp = (((lead & 0x1F) as u32) << 6) | ((b[i + 1] & 0x3F) as u32);
                if idx == target {
                    return cp as u16;
                }
                idx += 1;
                i += 2;
            } else if (lead & 0xF0) == 0xE0 {
                let cp = (((lead & 0x0F) as u32) << 12)
                    | (((b[i + 1] & 0x3F) as u32) << 6)
                    | ((b[i + 2] & 0x3F) as u32);
                if idx == target {
                    return cp as u16;
                }
                idx += 1;
                i += 3;
            } else {
                let cp = (((lead & 0x07) as u32) << 18)
                    | (((b[i + 1] & 0x3F) as u32) << 12)
                    | (((b[i + 2] & 0x3F) as u32) << 6)
                    | ((b[i + 3] & 0x3F) as u32);
                let v = cp - 0x10000;
                let hi = (0xD800 + (v >> 10)) as u16;
                let lo = (0xDC00 + (v & 0x3FF)) as u16;
                if idx == target {
                    return hi;
                }
                if idx + 1 == target {
                    return lo;
                }
                idx += 2;
                i += 4;
            }
        }
        0
    }

    fn count_utf16(&self) -> usize {
        let mut idx = 0usize;
        let mut i = 0usize;
        while i < self.bytes.len() {
            let lead = self.bytes[i];
            if lead < 0x80 {
                idx += 1;
                i += 1;
            } else if (lead & 0xE0) == 0xC0 {
                idx += 1;
                i += 2;
            } else if (lead & 0xF0) == 0xE0 {
                idx += 1;
                i += 3;
            } else {
                idx += 2;
                i += 4;
            }
        }
        idx
    }

    fn to_utf8_lossy(&self) -> String {
        if self.is_ascii() {
            return String::from_utf8(self.bytes.clone()).unwrap();
        }
        let mut out = String::with_capacity(self.bytes.len());
        let mut i = 0usize;
        while i < self.bytes.len() {
            let lead = self.bytes[i];
            if lead < 0x80 {
                out.push(lead as char);
                i += 1;
            } else if (lead & 0xE0) == 0xC0 {
                let cp = (((lead & 0x1F) as u32) << 6) | ((self.bytes[i + 1] & 0x3F) as u32);
                out.push(char::from_u32(cp).unwrap());
                i += 2;
            } else if (lead & 0xF0) == 0xE0 {
                let cp = (((lead & 0x0F) as u32) << 12)
                    | (((self.bytes[i + 1] & 0x3F) as u32) << 6)
                    | ((self.bytes[i + 2] & 0x3F) as u32);
                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                i += 3;
            } else {
                let cp = (((lead & 0x07) as u32) << 18)
                    | (((self.bytes[i + 1] & 0x3F) as u32) << 12)
                    | (((self.bytes[i + 2] & 0x3F) as u32) << 6)
                    | ((self.bytes[i + 3] & 0x3F) as u32);
                out.push(char::from_u32(cp).unwrap());
                i += 4;
            }
        }
        out
    }
}

fn concat_dual_flat() -> u64 {
    let mut s = DualStr::Latin1(Vec::new());
    for _ in 0..CONCAT_ITERS {
        s.push_latin1(b"ab");
    }
    let mut acc = 0u64;
    let len = s.utf16_len();
    let mut j = 0;
    while j < len {
        acc += s.char_code_at(j) as u64;
        j += 97;
    }
    acc + len as u64
}

fn concat_dual_rope() -> u64 {
    let mut pool = DualRopePool::new();
    let ab = pool.leaf(DualStr::Latin1(b"ab".to_vec()));
    let mut cur = pool.leaf(DualStr::Latin1(Vec::new()));
    for _ in 0..CONCAT_ITERS {
        cur = pool.concat(cur, ab);
    }
    let len = pool.len(cur);
    let mut acc = 0u64;
    let mut j = 0;
    while j < len {
        acc += pool.char_code_at(cur, j) as u64;
        j += 97;
    }
    acc + len as u64
}

fn concat_wtf8_flat() -> u64 {
    let mut s = Wtf8Str { bytes: Vec::new() };
    for _ in 0..CONCAT_ITERS {
        s.push_bytes(b"ab");
    }
    let mut acc = 0u64;
    let len = s.count_utf16();
    let mut j = 0;
    while j < len {
        acc += s.char_code_at_utf16(j) as u64;
        j += 97;
    }
    acc + len as u64
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 2 && args[0] == "--rss-mode" {
        let out = match args[1].as_str() {
            "dual_flat" => concat_dual_flat(),
            "dual_rope" => concat_dual_rope(),
            "wtf8_flat" => concat_wtf8_flat(),
            other => panic!("modo desconocido: {other}"),
        };
        println!("{out}");
        return;
    }

    println!("# Estudio empírico de codificación de strings — Fase 2 (ADR-0008)\n");

    // 1. Concatenación + muestreo charCodeAt
    let (df, o_df) = measure(concat_dual_flat);
    let (dr, o_dr) = measure(concat_dual_rope);
    let (wf, o_wf) = measure(concat_wtf8_flat);
    assert_eq!(o_df, o_dr);
    assert_eq!(o_df, o_wf);
    println!("### 1. `concat_loop` (100k `s += \"ab\"` + `charCodeAt` cada 97)");
    println!("| Implementación | Mediana | stdev | p95 | Checksum |");
    println!("|---|---:|---:|---:|---:|");
    println!("| `dual_flat` | {:.3} ms | {:.3} ms | {:.3} ms | `{o_df}` |", df.median_ms, df.stdev_ms, df.p95_ms);
    println!("| `dual_rope` | {:.3} ms | {:.3} ms | {:.3} ms | `{o_dr}` |", dr.median_ms, dr.stdev_ms, dr.p95_ms);
    println!("| `wtf8_flat` | {:.3} ms | {:.3} ms | {:.3} ms | `{o_wf}` |", wf.median_ms, wf.stdev_ms, wf.p95_ms);

    // 2. Acceso aleatorio por índice UTF-16 en texto mixto (ASCII + emoji + lone surrogate)
    let mut mixed_utf16: Vec<u16> = Vec::with_capacity(2048);
    for i in 0..512u16 {
        mixed_utf16.push((b'a' + (i % 26) as u8) as u16);
    }
    mixed_utf16.extend_from_slice(&[0xD83D, 0xDE00]); // emoji U+1F600
    mixed_utf16.push(0xD800); // lone surrogate
    mixed_utf16.extend_from_slice(&[0x00E9, 0x00F1]); // é, ñ
    for i in 0..512u16 {
        mixed_utf16.push((b'0' + (i % 10) as u8) as u16);
    }
    let dual_mixed = DualStr::from_utf16(&mixed_utf16);
    let wtf8_mixed = Wtf8Str::from_utf16(&mixed_utf16);
    let mlen = mixed_utf16.len();
    let indices: Vec<usize> = {
        let mut rng = 0xdead_beef_cafe_babdu64;
        (0..INDEX_ITERS)
            .map(|_| (xorshift64(&mut rng) as usize) % mlen)
            .collect()
    };
    let (di, o_di) = measure(|| {
        let mut acc = 0u64;
        for &idx in &indices {
            acc = acc.wrapping_add(dual_mixed.char_code_at(idx) as u64);
        }
        acc
    });
    let (wi, o_wi) = measure(|| {
        let mut acc = 0u64;
        for &idx in &indices {
            acc = acc.wrapping_add(wtf8_mixed.char_code_at_utf16(idx) as u64);
        }
        acc
    });
    assert_eq!(o_di, o_wi);
    println!("\n### 2. `utf16_random_index` (1M accesos, texto mixto {mlen} unidades UTF-16)");
    println!("- Tamaño en bytes: `DualStr` = {} B, `Wtf8Str` = {} B", dual_mixed.byte_len(), wtf8_mixed.byte_len());
    println!("| Implementación | Mediana | stdev | p95 | Checksum |");
    println!("|---|---:|---:|---:|---:|");
    println!("| `dual_utf16` | {:.3} ms | {:.3} ms | {:.3} ms | `{o_di}` |", di.median_ms, di.stdev_ms, di.p95_ms);
    println!("| `wtf8` | {:.3} ms | {:.3} ms | {:.3} ms | `{o_wi}` |", wi.median_ms, wi.stdev_ms, wi.p95_ms);

    // 3. Roundtrip a UTF-8 (frontera host/FFI)
    let (du, o_du) = measure(|| {
        let mut acc = 0u64;
        for _ in 0..2000 {
            acc = acc.wrapping_add(dual_mixed.to_utf8_lossy().len() as u64);
        }
        acc
    });
    let (wu, o_wu) = measure(|| {
        let mut acc = 0u64;
        for _ in 0..2000 {
            acc = acc.wrapping_add(wtf8_mixed.to_utf8_lossy().len() as u64);
        }
        acc
    });
    assert_eq!(o_du, o_wu);
    println!("\n### 3. `rust_utf8_roundtrip` (2000 conversiones texto mixto)");
    println!("| Implementación | Mediana | stdev | p95 | Checksum |");
    println!("|---|---:|---:|---:|---:|");
    println!("| `dual_utf16` | {:.3} ms | {:.3} ms | {:.3} ms | `{o_du}` |", du.median_ms, du.stdev_ms, du.p95_ms);
    println!("| `wtf8` | {:.3} ms | {:.3} ms | {:.3} ms | `{o_wu}` |", wu.median_ms, wu.stdev_ms, wu.p95_ms);

    // 4. Internado de átomos
    let names: Vec<String> = [
        "id", "count", "tags", "weight", "onClick", "className", "children", "value",
        "length", "prototype", "constructor", "toString", "valueOf", "message", "name",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (ia, o_ia) = measure(|| {
        let mut map: HashMap<String, u32> = HashMap::new();
        let mut next = 0u32;
        let mut acc = 0u64;
        for i in 0..INTERN_ITERS {
            let key = &names[i % names.len()];
            let id = *map.entry(key.clone()).or_insert_with(|| {
                let id = next;
                next += 1;
                id
            });
            acc += id as u64;
        }
        acc
    });
    println!("\n### 4. `intern_atoms` (50k lookups/internados, 15 claves)");
    println!("- Mediana: {:.3} ms (stdev {:.3} ms, p95 {:.3} ms, checksum `{o_ia}`)", ia.median_ms, ia.stdev_ms, ia.p95_ms);
}
