//! Experimento de Fase 1 (ADR-0006): handles indexados vs. punteros comprimidos
//! y arrays Compact64 vs. unboxed.
//!
//! Vive fuera de `crates/*` para que el `unsafe` experimental necesario para
//! evaluar punteros comprimidos nunca contamine el workspace con
//! `unsafe_code = "deny"`.
//!
//! Compilar: rustc --edition 2024 -C opt-level=3 -C codegen-units=1 \
//!             benchmarks/experiments/heap-refs.rs -o /tmp/heap-refs
//! Ejecutar: /tmp/heap-refs [--rss-mode <impl> <n>]

use std::hint::black_box;
use std::time::Instant;

const RUNS: usize = 10;
const OBJ_WORDS: usize = 4; // header/next (u64), x, y, z en slots de 8 B -> 32 B/objeto

#[derive(Clone, Copy)]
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

fn next_rand(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

fn shuffled_indices(n: usize) -> Vec<u32> {
    let mut perm: Vec<u32> = (0..n as u32).collect();
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    for i in (1..n).rev() {
        let j = (next_rand(&mut rng) as usize) % (i + 1);
        perm.swap(i, j);
    }
    perm
}

// ------------------------------------------------------------ HandleTableRaw
struct HandleTableRaw {
    offsets: Vec<u32>, // índice de palabra (u64) en `heap`
    heap: Vec<u64>,
}

impl HandleTableRaw {
    fn new(n: usize, perm: &[u32]) -> Self {
        let mut heap = vec![0u64; n * OBJ_WORDS];
        let mut offsets = Vec::with_capacity(n);
        for i in 0..n {
            let off = i * OBJ_WORDS;
            let next = perm[(i + 1) % n];
            let me = perm[i] as usize;
            if offsets.len() <= me {
                offsets.resize(me + 1, 0);
            }
            let _ = next;
            heap[off] = i as u64;
            heap[off + 1] = i as u64;
            heap[off + 2] = (i as u64) * 2;
            heap[off + 3] = (i as u64) * 3;
        }
        // Construye ciclo único pasando por todos los handles: perm[k] -> perm[k+1].
        offsets.clear();
        for i in 0..n {
            offsets.push((i * OBJ_WORDS) as u32);
        }
        for k in 0..n {
            let cur = perm[k] as usize;
            let nxt = perm[(k + 1) % n] as u64;
            let off = offsets[cur] as usize;
            heap[off] = nxt;
        }
        Self { offsets, heap }
    }

    fn bytes_per_obj(&self, n: usize) -> f64 {
        ((self.heap.len() * 8) + (self.offsets.len() * 4)) as f64 / n as f64
    }

    fn seq_rw(&mut self, n: usize) -> u64 {
        let mut acc = 0u64;
        for h in 0..n {
            let off = self.offsets[h] as usize;
            let x = self.heap[off + 1];
            let y = self.heap[off + 2];
            let z = self.heap[off + 3];
            acc = (acc + x + y * 3 + z * 5) % 1_000_000_007;
            self.heap[off + 1] = x;
        }
        acc
    }

    fn rand_chase(&self, start: u32, steps: usize) -> u64 {
        let mut cur = start;
        let mut acc = 0u64;
        for _ in 0..steps {
            let off = self.offsets[cur as usize] as usize;
            acc = acc.wrapping_add(self.heap[off + 1]);
            cur = self.heap[off] as u32;
        }
        acc
    }

    fn mark_sim(&self, start: u32, n: usize) -> u64 {
        let mut marked = vec![0u64; n.div_ceil(64)];
        let mut cur = start as usize;
        let mut count = 0u64;
        loop {
            let w = cur >> 6;
            let b = 1u64 << (cur & 63);
            if (marked[w] & b) != 0 {
                break;
            }
            marked[w] |= b;
            count += 1;
            let off = self.offsets[cur] as usize;
            cur = self.heap[off] as usize;
        }
        count
    }

    fn compact_25(&mut self, n: usize) -> u64 {
        let move_count = n / 4;
        let base_words = n * OBJ_WORDS;
        self.heap.resize(base_words + move_count * OBJ_WORDS, 0);
        for h in 0..move_count {
            let old_off = self.offsets[h] as usize;
            let new_off = base_words + h * OBJ_WORDS;
            for w in 0..OBJ_WORDS {
                self.heap[new_off + w] = self.heap[old_off + w];
            }
            self.offsets[h] = new_off as u32;
        }
        let mut check = 0u64;
        for h in 0..n {
            let off = self.offsets[h] as usize;
            check = check.wrapping_add(self.heap[off + 1]);
        }
        self.heap.truncate(base_words);
        check
    }
}

// ------------------------------------------------------------ HandleTableGen
#[derive(Clone, Copy)]
struct GenEntry {
    offset: u32,
    generation: u32,
}

struct HandleTableGen {
    entries: Vec<GenEntry>,
    heap: Vec<u64>,
}

impl HandleTableGen {
    fn new(n: usize, perm: &[u32]) -> Self {
        let mut heap = vec![0u64; n * OBJ_WORDS];
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            let off = i * OBJ_WORDS;
            heap[off + 1] = i as u64;
            heap[off + 2] = (i as u64) * 2;
            heap[off + 3] = (i as u64) * 3;
            entries.push(GenEntry {
                offset: off as u32,
                generation: 1,
            });
        }
        for k in 0..n {
            let cur = perm[k] as usize;
            let nxt = perm[(k + 1) % n] as u64;
            let off = entries[cur].offset as usize;
            heap[off] = (1u64 << 32) | nxt; // (gen << 32) | idx
        }
        Self { entries, heap }
    }

    fn bytes_per_obj(&self, n: usize) -> f64 {
        ((self.heap.len() * 8) + (self.entries.len() * 8)) as f64 / n as f64
    }

    #[inline]
    fn resolve(&self, packed: u64) -> usize {
        let idx = (packed & 0xffff_ffff) as usize;
        let expected_gen = (packed >> 32) as u32;
        let entry = self.entries[idx];
        assert_eq!(entry.generation, expected_gen, "handle obsoleto");
        entry.offset as usize
    }

    fn seq_rw(&mut self, n: usize) -> u64 {
        let mut acc = 0u64;
        for h in 0..n {
            let packed = (1u64 << 32) | (h as u64);
            let off = self.resolve(packed);
            let x = self.heap[off + 1];
            let y = self.heap[off + 2];
            let z = self.heap[off + 3];
            acc = (acc + x + y * 3 + z * 5) % 1_000_000_007;
            self.heap[off + 1] = x;
        }
        acc
    }

    fn rand_chase(&self, start: u32, steps: usize) -> u64 {
        let mut cur = (1u64 << 32) | (start as u64);
        let mut acc = 0u64;
        for _ in 0..steps {
            let off = self.resolve(cur);
            acc = acc.wrapping_add(self.heap[off + 1]);
            cur = self.heap[off];
        }
        acc
    }

    fn mark_sim(&self, start: u32, n: usize) -> u64 {
        let mut marked = vec![0u64; n.div_ceil(64)];
        let mut cur = (1u64 << 32) | (start as u64);
        let mut count = 0u64;
        loop {
            let idx = (cur & 0xffff_ffff) as usize;
            let w = idx >> 6;
            let b = 1u64 << (idx & 63);
            if (marked[w] & b) != 0 {
                break;
            }
            marked[w] |= b;
            count += 1;
            let off = self.resolve(cur);
            cur = self.heap[off];
        }
        count
    }

    fn compact_25(&mut self, n: usize) -> u64 {
        let move_count = n / 4;
        let base_words = n * OBJ_WORDS;
        self.heap.resize(base_words + move_count * OBJ_WORDS, 0);
        for h in 0..move_count {
            let old_off = self.entries[h].offset as usize;
            let new_off = base_words + h * OBJ_WORDS;
            for w in 0..OBJ_WORDS {
                self.heap[new_off + w] = self.heap[old_off + w];
            }
            self.entries[h].offset = new_off as u32;
        }
        let mut check = 0u64;
        for h in 0..n {
            let off = self.entries[h].offset as usize;
            check = check.wrapping_add(self.heap[off + 1]);
        }
        self.heap.truncate(base_words);
        check
    }
}

// ------------------------------------------------------------ CompressedPtr (unsafe aislado)
struct CompressedHeap {
    heap: Vec<u64>,
}

impl CompressedHeap {
    fn new(n: usize, perm: &[u32]) -> Self {
        let mut heap = vec![0u64; n * OBJ_WORDS];
        for i in 0..n {
            let off = i * OBJ_WORDS;
            heap[off + 1] = i as u64;
            heap[off + 2] = (i as u64) * 2;
            heap[off + 3] = (i as u64) * 3;
        }
        for k in 0..n {
            let cur_off = (perm[k] as usize) * OBJ_WORDS;
            let nxt_handle = ((perm[(k + 1) % n] as usize) * OBJ_WORDS) as u32;
            heap[cur_off] = nxt_handle as u64;
        }
        Self { heap }
    }

    fn bytes_per_obj(&self, n: usize) -> f64 {
        (self.heap.len() * 8) as f64 / n as f64
    }

    fn seq_rw(&mut self, n: usize) -> u64 {
        let base = self.heap.as_mut_ptr();
        let mut acc = 0u64;
        for h in 0..n {
            let off = h * OBJ_WORDS;
            // SAFETY: off + 3 < n * OBJ_WORDS == self.heap.len().
            unsafe {
                let p = base.add(off);
                let x = *p.add(1);
                let y = *p.add(2);
                let z = *p.add(3);
                acc = (acc + x + y * 3 + z * 5) % 1_000_000_007;
                *p.add(1) = x;
            }
        }
        acc
    }

    fn rand_chase(&self, start: u32, steps: usize) -> u64 {
        let base = self.heap.as_ptr();
        let mut cur = (start as usize) * OBJ_WORDS;
        let mut acc = 0u64;
        for _ in 0..steps {
            // SAFETY: todos los offsets almacenados son múltiplos de OBJ_WORDS < heap.len().
            unsafe {
                let p = base.add(cur);
                acc = acc.wrapping_add(*p.add(1));
                cur = (*p) as usize;
            }
        }
        acc
    }

    fn mark_sim(&self, start: u32, n: usize) -> u64 {
        let mut marked = vec![0u64; n.div_ceil(64)];
        let base = self.heap.as_ptr();
        let mut cur = (start as usize) * OBJ_WORDS;
        let mut count = 0u64;
        loop {
            let idx = cur / OBJ_WORDS;
            let w = idx >> 6;
            let b = 1u64 << (idx & 63);
            if (marked[w] & b) != 0 {
                break;
            }
            marked[w] |= b;
            count += 1;
            // SAFETY: cur está en rango y alineado a OBJ_WORDS.
            unsafe {
                cur = (*base.add(cur)) as usize;
            }
        }
        count
    }

    fn compact_25(&mut self, n: usize) -> u64 {
        let move_count = n / 4;
        let base_words = n * OBJ_WORDS;
        let moved_limit = move_count * OBJ_WORDS;
        self.heap.resize(base_words + moved_limit, 0);
        for i in 0..move_count {
            let old_off = i * OBJ_WORDS;
            let new_off = base_words + i * OBJ_WORDS;
            for w in 0..OBJ_WORDS {
                self.heap[new_off + w] = self.heap[old_off + w];
            }
        }
        // Sin tabla de indirección, compactar obliga a escanear todo el heap
        // vivo y reescribir cualquier referencia que apunte a un objeto movido.
        for i in 0..n {
            let off = if i < move_count {
                base_words + i * OBJ_WORDS
            } else {
                i * OBJ_WORDS
            };
            let target = self.heap[off] as usize;
            if target < moved_limit {
                self.heap[off] = (base_words + target) as u64;
            }
        }
        let mut check = 0u64;
        for i in 0..n {
            let off = if i < move_count {
                base_words + i * OBJ_WORDS
            } else {
                i * OBJ_WORDS
            };
            check = check.wrapping_add(self.heap[off + 1]);
        }
        self.heap.truncate(base_words);
        check
    }
}

// ------------------------------------------------------------ Arrays (500k)
fn bench_arrays() {
    const LEN: usize = 500_000;
    const TAG_INT32: u64 = 0xfff9_0000_0000_0000;
    const TAG_MASK: u64 = 0xffff_0000_0000_0000;

    let (s_c64, o_c64) = measure(|| {
        let mut a: Vec<u64> = Vec::with_capacity(LEN);
        for i in 0..LEN {
            a.push(TAG_INT32 | ((i % 251) as u64));
        }
        let mut acc = 0i64;
        for &v in &a {
            if (v & TAG_MASK) == TAG_INT32 {
                acc += (v as u32 as i32) as i64;
            } else {
                acc += f64::from_bits(v) as i64;
            }
        }
        acc as u64
    });

    let (s_i32, o_i32) = measure(|| {
        let mut a: Vec<i32> = Vec::with_capacity(LEN);
        for i in 0..LEN {
            a.push((i % 251) as i32);
        }
        let mut acc = 0i64;
        for &v in &a {
            acc += v as i64;
        }
        acc as u64
    });

    let (s_f64, o_f64) = measure(|| {
        let mut a: Vec<f64> = Vec::with_capacity(LEN);
        for i in 0..LEN {
            a.push((i % 251) as f64);
        }
        let mut acc = 0.0f64;
        for &v in &a {
            acc += v;
        }
        acc as u64
    });

    assert_eq!(o_c64, o_i32);
    assert_eq!(o_c64, o_f64);
    println!("### Arrays densos (500 000 elementos, push + suma)");
    println!("| Representación | Bytes/elem | Mediana | stdev | p95 |");
    println!("|---|---:|---:|---:|---:|");
    println!(
        "| `Compact64` (`Vec<u64>` + tag) | 8 B | {:.3} ms | {:.3} ms | {:.3} ms |",
        s_c64.median_ms, s_c64.stdev_ms, s_c64.p95_ms
    );
    println!(
        "| unboxed `i32` (`Vec<i32>`) | 4 B | {:.3} ms | {:.3} ms | {:.3} ms |",
        s_i32.median_ms, s_i32.stdev_ms, s_i32.p95_ms
    );
    println!(
        "| unboxed `f64` (`Vec<f64>`) | 8 B | {:.3} ms | {:.3} ms | {:.3} ms |",
        s_f64.median_ms, s_f64.stdev_ms, s_f64.p95_ms
    );
}

fn measure_with_setup<S, F: FnMut(&mut S) -> u64>(mut setup: impl FnMut() -> S, mut f: F) -> (Stats, u64) {
    let mut warm = setup();
    let expected = f(&mut warm);
    let mut samples = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let mut state = setup();
        let t0 = Instant::now();
        let out = black_box(f(&mut state));
        let dt = t0.elapsed().as_nanos();
        assert_eq!(out, expected, "checksum divergente");
        samples.push(dt);
    }
    (stats_ms(&samples), expected)
}

fn run_scale(n: usize) {
    let perm = shuffled_indices(n);
    let start = perm[0];
    let steps = n * 4;

    let mut raw = HandleTableRaw::new(n, &perm);
    let mut gen_tbl = HandleTableGen::new(n, &perm);
    let mut cmp = CompressedHeap::new(n, &perm);

    println!("\n### Escala N = {n} objetos (4 slots/obj = 32 B payload)");
    println!(
        "- Memoria lógica/obj: `handle_raw` = {:.1} B, `handle_gen` = {:.1} B, `compressed_ptr` = {:.1} B",
        raw.bytes_per_obj(n),
        gen_tbl.bytes_per_obj(n),
        cmp.bytes_per_obj(n)
    );
    println!("| Carga | `handle_raw` (med / p95) | `handle_gen` (med / p95) | `compressed_ptr` (med / p95) |");
    println!("|---|---:|---:|---:|");

    let (r_seq, or_seq) = measure(|| raw.seq_rw(n));
    let (g_seq, og_seq) = measure(|| gen_tbl.seq_rw(n));
    let (c_seq, oc_seq) = measure(|| cmp.seq_rw(n));
    assert_eq!(or_seq, og_seq);
    assert_eq!(or_seq, oc_seq);
    println!(
        "| `seq_rw` | {:.3} / {:.3} ms | {:.3} / {:.3} ms | {:.3} / {:.3} ms |",
        r_seq.median_ms, r_seq.p95_ms, g_seq.median_ms, g_seq.p95_ms, c_seq.median_ms, c_seq.p95_ms
    );

    let (r_ch, or_ch) = measure(|| raw.rand_chase(start, steps));
    let (g_ch, og_ch) = measure(|| gen_tbl.rand_chase(start, steps));
    let (c_ch, oc_ch) = measure(|| cmp.rand_chase(start, steps));
    assert_eq!(or_ch, og_ch);
    assert_eq!(or_ch, oc_ch);
    println!(
        "| `rand_chase` ({steps} saltos) | {:.3} / {:.3} ms | {:.3} / {:.3} ms | {:.3} / {:.3} ms |",
        r_ch.median_ms, r_ch.p95_ms, g_ch.median_ms, g_ch.p95_ms, c_ch.median_ms, c_ch.p95_ms
    );

    let (r_mk, or_mk) = measure(|| raw.mark_sim(start, n));
    let (g_mk, og_mk) = measure(|| gen_tbl.mark_sim(start, n));
    let (c_mk, oc_mk) = measure(|| cmp.mark_sim(start, n));
    assert_eq!(or_mk, n as u64);
    assert_eq!(or_mk, og_mk);
    assert_eq!(or_mk, oc_mk);
    println!(
        "| `mark_sim` | {:.3} / {:.3} ms | {:.3} / {:.3} ms | {:.3} / {:.3} ms |",
        r_mk.median_ms, r_mk.p95_ms, g_mk.median_ms, g_mk.p95_ms, c_mk.median_ms, c_mk.p95_ms
    );

    let (r_cp, or_cp) = measure_with_setup(
        || HandleTableRaw {
            offsets: raw.offsets.clone(),
            heap: raw.heap.clone(),
        },
        |h| h.compact_25(n),
    );
    let (g_cp, og_cp) = measure_with_setup(
        || HandleTableGen {
            entries: gen_tbl.entries.clone(),
            heap: gen_tbl.heap.clone(),
        },
        |h| h.compact_25(n),
    );
    let (c_cp, oc_cp) = measure_with_setup(
        || CompressedHeap {
            heap: cmp.heap.clone(),
        },
        |h| h.compact_25(n),
    );
    assert_eq!(or_cp, og_cp);
    assert_eq!(or_cp, oc_cp);
    println!(
        "| `compact_25` (puro, sin clone) | {:.3} / {:.3} ms | {:.3} / {:.3} ms | {:.3} / {:.3} ms |",
        r_cp.median_ms, r_cp.p95_ms, g_cp.median_ms, g_cp.p95_ms, c_cp.median_ms, c_cp.p95_ms
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 3 && args[0] == "--rss-mode" {
        let n: usize = args[2].parse().expect("n");
        let perm = shuffled_indices(n);
        let out = match args[1].as_str() {
            "handle_raw" => HandleTableRaw::new(n, &perm).rand_chase(perm[0], n),
            "handle_gen" => HandleTableGen::new(n, &perm).rand_chase(perm[0], n),
            "compressed_ptr" => CompressedHeap::new(n, &perm).rand_chase(perm[0], n),
            other => panic!("modo desconocido: {other}"),
        };
        println!("{out}");
        return;
    }
    println!("# Estudio empírico de referencias de heap — Fase 1 (ADR-0006)\n");
    for n in [10_000usize, 100_000, 1_000_000] {
        run_scale(n);
    }
    println!();
    bench_arrays();
}
