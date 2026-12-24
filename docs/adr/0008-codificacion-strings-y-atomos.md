# ADR-0008: Codificación interna de strings y tabla de átomos

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 2
- **Especificación v4.0:** secciones 15, 19, 20, 23, 24

## Contexto

ECMAScript indexa strings por unidades de código UTF-16 de 16 bits y admite
*lone surrogates* (`0xD800..=0xDFFF`) que no son UTF-8 válido. Además, los
nombres de propiedades se internan como átomos (`AtomId`) comparables en
`O(1)`. La especificación v4.0 (§15 y §24) exige decidir mediante ADR la
codificación interna de strings (UTF-8/WTF-8 vs. Latin-1/UTF-16 dual, ropes
y compartición).

## Opciones consideradas

### Opción A: dual Latin-1 / UTF-16 plano (*flat*) (adoptada)

- `JsString::Latin1(Vec<u8>)` para cadenas con todos los puntos de código
  `<= 0xFF` (`1 B/unidad`, indexación UTF-16 `O(1)`).
- `JsString::Utf16(Vec<u16>)` en cuanto aparece cualquier unidad `> 0xFF`
  (incluidos *lone surrogates*, indexación UTF-16 `O(1)`).
- Concatenación con `try_reserve` (sin pánicos ante OOM) y crecimiento
  amortizado de vector.
- Compromiso: una cadena con un único carácter fuera de Latin-1 pasa a
  `2 B/unidad` y la conversión a UTF-8 en la frontera host/FFI paga un
  escaneo ligero (`1.28×` respecto a WTF-8).

### Opción B: dual Latin-1 / UTF-16 con *ropes* / árboles cons

- Evita copiar en concatenaciones persistentes inmutables (`a + b + c`).
- Descartada para Fase 2: en `concat_loop` (`100k` `s += "ab"` + muestreo
  `charCodeAt`), fue **13.2× más lenta** (`1.256 ms` vs. `0.095 ms`) y usó
  **2.7× más RSS** (`6368 KiB` vs. `2356 KiB`) por presión de asignación de
  nodos.

### Opción C: WTF-8 plano

- Interoperabilidad casi directa con `&str` en Rust (`2.438 ms` vs.
  `3.118 ms` en roundtrip).
- Descartada: sin tablas auxiliares de mapeo, indexar por posición UTF-16
  degrada a `O(n)` en textos con emoji o *lone surrogates* (`604.010 ms` vs.
  `0.326 ms`, **1853× más lenta**; y `142.728 ms` en `concat_loop`).

## Decisión

1. Adoptar **dual Latin-1 / UTF-16 plano (`JsString`)** en `negu-runtime`
   con `try_concat` y soporte exacto de *lone surrogates* (`0xD800..=0xDFFF`).
2. Adoptar **`AtomTable` (`AtomId(u32)`)** con hash FNV-1a `no_std`, átomos
   estáticos predefinidos (`well_known::*`) separables de átomos dinámicos
   por instancia (`spec §19`).
3. Diferir *ropes* y SSO (small string optimization) hasta que workloads
   reales de Fase 3/5 demuestren necesidad empírica.

## Evidencia

Experimento reproducible en `benchmarks/experiments/strings.rs`
(`rustc 1.97.1 --edition 2024 -C opt-level=3 -C codegen-units=1`, salida en
`benchmarks/results/fase2_strings_20261224/report.md`, `n = 10`, 1 warmup):

| Carga | `dual_flat` | `dual_rope` | `wtf8_flat` |
|---|---:|---:|---:|
| `concat_loop` (100k + `charCodeAt`) | **0.095 ms** (`±0.013`) | 1.256 ms (`±0.482`) | 142.728 ms (`±0.481`) |
| `concat_loop` RSS (`rss-run`) | **2356 KiB** | 6368 KiB | 2544 KiB |
| `utf16_random_index` (1M, 1029 u16) | **0.326 ms** (`±0.055`, 2058 B) | — | 604.010 ms (`±2.279`, 1035 B) |
| `rust_utf8_roundtrip` (2000 conv.) | 3.118 ms (`±0.053`) | — | **2.438 ms** (`±0.024`) |

- `intern_atoms` (50k lookups/internados, 15 claves): `1.304 ms` (`±0.011 ms`).

## Consecuencias

- Más fácil: implementar `String.prototype` con indexación UTF-16 `O(1)`
  fiel a ECMA-262, mantener `no_std` y cero `unsafe`, y ahorrar 50% de
  memoria en texto ASCII/Latin-1.
- Más difícil: cadenas mayormente ASCII con un único emoji ocupan `2 B/u16`;
  la conversión a UTF-8 en FFI requiere copia cuando hay caracteres no ASCII.
- Impacto en perfiles: válido para Nano, Core y Full.
