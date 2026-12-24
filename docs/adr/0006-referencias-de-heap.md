# ADR-0006: Referencias de heap (handles indexados con indirección)

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 1
- **Especificación v4.0:** secciones 13, 14, 20, 23, 24

## Contexto

`Compact64` (`ADR-0005`) reserva 32 bits (`ObjectHandle(u32)`) para
referencias a objetos. La especificación v4.0 (§13 y §24) exige decidir
mediante evidencia si esos 32 bits representan **handles indexados en una
tabla por instancia** o **punteros comprimidos** respecto a una base contigua
del heap (estilo V8), además de medir arrays densos `Compact64` frente a
almacenamiento *unboxed*.

## Opciones consideradas

### Opción A: handles indexados sin generación interna (`handle_raw`) (adoptada)

- `ObjectHandle(u32)` indexa una tabla por instancia (`offsets: Vec<u32>`)
  que apunta al desplazamiento actual en el heap.
- Sobrecoste: `4 B/objeto` y una indirección adicional en accesos aleatorios.
- Ventajas: 100% seguro en Rust (`unsafe_code = "deny"`), portátil a
  `wasm32-unknown-unknown` y embebidos `no_std` sin MMU ni reserva virtual
  contigua, compactación sin reescribir referencias en frames/campos, y
  aislamiento total frente a exponer direcciones físicas por FFI (`AGENTS.md`
  §9). La detección de handles obsoletos en la frontera FFI puede vivir en
  una pequeña tabla generacional separada sin gravar las rutas internas.

### Opción B: handles indexados con generación interna (`handle_gen`)

- Cada entrada guarda `(offset: u32, generation: u32)` (`8 B/objeto`).
- Detecta handles obsoletos incluso en código interno, pero duplica el
  sobrecoste de la tabla (`+8 B/obj`) y añade `+9–22%` de latencia sobre
  `handle_raw` en persecución aleatoria y marcado a escala de `1M` objetos.

### Opción C: punteros comprimidos respecto a base contigua (`compressed_ptr`)

- `ObjectHandle(u32)` codifica un desplazamiento alineado (`base + (h << 3)`,
  hasta `32 GiB`).
- Sin tabla de indirección (`0 B/obj` extra) y la menor latencia en accesos
  aleatorios puros (`1.42×–1.90×` más rápido que `handle_raw` en
  `rand_chase`), pero exige `unsafe` en cada dereferencia, reserva virtual
  contigua (`mmap`/`VirtualAlloc`), fricción en `wasm32`/`P3` y escaneo
  completo de referencias vivas al compactar.

## Decisión

1. Adoptar **handles indexados sin generación interna (`handle_raw`,
   `4 B/objeto`)** como significado interno de `ObjectHandle(u32)` para el
   heap y el GC Mark-and-Sweep preciso de Fase 2.
2. Reservar la validación generacional para la **frontera FFI** (`libnegu`,
   Fase 4) o builds de diagnóstico, evitando pagar `8 B/objeto` en cada
   dereferencia interna de la VM.
3. Mantener el acceso a slots encapsulado tras una API mínima en `negu-gc` /
   `negu-runtime` para que, si perfiles reales de Fase 2–5 demuestran que la
   indirección es un cuello de botella dominante en escritorio/móvil, pueda
   evaluarse un backend opcional de punteros comprimidos **sin cambiar** el
   layout de `Compact64` ni el formato `.nbc`.
4. **Arrays numéricos:** registrar que `unboxed i32` iguala el throughput de
   `Compact64` usando la mitad de memoria (`4 B/elem` vs. `8 B/elem`), por
   lo que el diseño de objetos array en Fase 2 deberá admitir un discriminante
   de almacenamiento interno para soportar backing stores densos *unboxed*.

## Evidencia

Experimento reproducible en `benchmarks/experiments/heap-refs.rs`
(compilado con `rustc 1.97.1 --edition 2024 -C opt-level=3 -C
codegen-units=1`, aislado fuera de `crates/*` para mantener `unsafe_code =
"deny"` en el workspace; salida guardada en
`benchmarks/results/fase1_heap_refs_20261224/report.md`):

**Objetos de 4 slots (`32 B` payload), `mediana / p95` (`n = 10`, 1 warmup):**

| Escala / carga | `handle_raw` (36 B/obj) | `handle_gen` (40 B/obj) | `compressed_ptr` (32 B/obj) |
|---|---:|---:|---:|
| `10k` / `seq_rw` | 0.027 / 0.027 ms | 0.027 / 0.030 ms | 0.027 / 0.027 ms |
| `10k` / `rand_chase` (40k) | 0.280 / 0.298 ms | 0.297 / 0.320 ms | **0.147 / 0.150 ms** |
| `10k` / `mark_sim` | 0.067 / 0.079 ms | 0.072 / 0.114 ms | **0.036 / 0.036 ms** |
| `10k` / `compact_25` | **0.012 / 0.049 ms** | **0.012 / 0.036 ms** | 0.016 / 0.045 ms |
| `100k` / `seq_rw` | 0.271 / 0.317 ms | 0.270 / 0.285 ms | 0.271 / 0.279 ms |
| `100k` / `rand_chase` (400k) | 8.148 / 8.461 ms | 8.915 / 9.766 ms | **4.594 / 4.770 ms** |
| `100k` / `mark_sim` | 2.057 / 2.436 ms | 2.232 / 2.373 ms | **1.138 / 1.203 ms** |
| `100k` / `compact_25` | **0.099 / 0.445 ms** | **0.097 / 0.341 ms** | 0.307 / 0.642 ms |
| `1M` / `seq_rw` | 3.016 / 3.756 ms | 2.987 / 3.584 ms | 2.947 / 3.571 ms |
| `1M` / `rand_chase` (4M) | 531.315 / 567.877 ms | 650.727 / 778.106 ms | **373.493 / 396.580 ms** |
| `1M` / `mark_sim` | 135.830 / 156.369 ms | 162.197 / 167.593 ms | **88.589 / 97.986 ms** |
| `1M` / `compact_25` | **7.094 / 9.946 ms** | **7.283 / 9.186 ms** | 9.777 / 12.038 ms |

**Pico RSS real (`N = 1 000 000`, vía `rss-run`, `parent_maxrss_kib = 1532 KiB`):**

- `compressed_ptr`: `37 196 KiB` (`36.32 MiB`)
- `handle_raw`: `41 064 KiB` (`40.10 MiB`, `+3.78 MiB`)
- `handle_gen`: `45 020 KiB` (`43.96 MiB`, `+7.64 MiB`)

**Arrays densos (`500 000` elementos, push + suma):**

- `Compact64` (`Vec<u64>` + tag, `8 B/elem`): `0.582 ms` (`stdev 0.032 ms`, `p95 0.643 ms`).
- `unboxed i32` (`Vec<i32>`, `4 B/elem`): `0.578 ms` (`stdev 0.009 ms`, `p95 0.594 ms`).
- `unboxed f64` (`Vec<f64>`, `8 B/elem`): `0.808 ms` (`stdev 0.006 ms`, `p95 0.817 ms`).

**Lectura honesta:** en el peor caso sintético (100% cache misses en
persecución aleatoria pura), `handle_raw` paga `1.42×–1.90×` respecto a
`compressed_ptr`. En acceso secuencial no hay diferencia, en compactación
(`compact_25`) `handle_raw` es `1.38×–3.10×` más rápido, y además conserva
seguridad total sin `unsafe`, portabilidad `no_std`/`wasm32`/`RTOS` y
cumplimiento natural del contrato de FFI.

## Consecuencias

- Más fácil: implementar el GC Mark-and-Sweep de Fase 2 en Rust seguro
  (`unsafe_code = "deny"`), soportar compactación futura sin reescribir
  punteros en pilas/campos, y compilar para `wasm32` y embebidos `P3`.
- Más difícil: alcanzar la latencia mínima teórica en grafos masivos de
  saltos aleatorios mientras la indirección siga activa (compensable
  parcialmente con localidad de shapes/inline slots y, si se demuestra
  necesario, con una estrategia opcional posterior).
- Impacto en perfiles: válido para Nano, Core y Full; un eventual perfil
  Performance futuro podrá reevaluar punteros comprimidos con datos reales.
