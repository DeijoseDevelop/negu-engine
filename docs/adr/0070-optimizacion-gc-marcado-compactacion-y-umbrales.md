# ADR-0070: Optimización del GC compartido (bitsets, fast-paths, recorte de cola y umbrales opt-in)

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** 5+ (preparación previa a Fase 7, etapa C3)
- **Especificación v4.0:** §§14, 15, 21

## Contexto

El recolector compartido `Mark-and-Sweep` (`crates/negu-gc/src/heap.rs`) mantenía:
- Tres vectores `Vec<bool>` de marcas (`1 B` por objeto/cadena/bigint), ocho veces más grandes que un bitset empaquetado.
- Llamadas a `mark_value` que evaluaban los tres `if let` incluso sobre primitivos (`f64`, inmediatos e `i32`).
- Un pase adicional de *ephemerons* aun cuando no había ningún `WeakMap` vivo, y un barrido completo de `bigints` incluso cuando la tabla estaba vacía (100 % de Nano y la mayoría de Core).
- Una tabla de saltos completa de 22 variantes en mark/sweep para `ObjectKind::Ordinary`.
- Capacidad retenida en las colas muertas de `self.objects` y `self.strings` tras picos transitorios.
- Falta de cobertura `gc_zeal=1` específica para callbacks reentrantes JS → host → JS, subclases con `super`/`new.target`, `Proxy`, iteradores personalizados/`async*`, `FinalizationRegistry`, interrupción y OOM bajo presión.

## Opciones consideradas

### Opción A: Bitsets `u64` + fast-paths + recorte de cola + umbrales adaptativos activos por defecto

- Reduce marcas a `1/8` (`u64` por 64 entradas), omite trabajo muerto y compacta metadatos sin mover objetos.
- Con `headroom = 256 KiB` y `max_growth = 300 %` por defecto, `gc-retained` redujo ciclos de 8 a 7 pero **elevó el pico en `13.5 %`** (`2 088 521 B → 2 371 510 B`).

### Opción B: Bitsets `u64` + fast-paths + recorte de cola + política adaptativa configurable (opt-in)

- Mantiene todas las ganancias estructurales y de memoria sin elevar el pico por defecto (`headroom = 0`, `max_growth_factor_pct = config.growth_factor_pct`).
- Expone `Heap::set_adaptive_policy(min_headroom_bytes, max_growth_factor_pct)` y `EngineBuilder::gc_adaptive_policy(...)` sin añadir campos públicos a `HeapConfig` (compatibilidad con literales existentes).
- En modo `fixed-handles` (Nano), el recorte de cola y la política adaptativa permanecen desactivados para preservar el techo estático conocido por adelantado.

## Decisión

Se adopta la **Opción B**. Cambios principales:
1. `GcBuffers` y `Tracer` usan `&mut [u64]` (`bitset_get`/`bitset_set` en `crates/negu-gc/src/roots.rs`), actualizando `Heap::with_fixed_budget` y `Heap::fixed_storage_bytes` a `div_ceil(64)`.
2. `Tracer::mark_value` descarta en 1 comparación todo valor con `value.raw_bits() < 0xfffa_0000_0000_0000` (todo `f64`, inmediato e `i32`).
3. `Heap::collect` omite el bucle de punto fijo de *ephemerons* cuando `live_weak_maps.is_empty()` y omite `bigint_marks`/barrido de `bigints` cuando `self.bigints.is_empty()`.
4. Fast-path para `ObjectKind::Ordinary` en marcado y barrido.
5. Compactación de metadatos sin mover objetos: cuando `!fixed_mode && !quarantine`, se truncan las colas libres de `self.objects`/`self.strings` tras el último handle vivo y se reconstruye la free-list en un solo paso, además de `shrink_to` sobre `obj_marks`/`str_marks` si exceden 4× su uso (>1024 palabras).
6. Ampliación de `crates/negu-engine/tests/gc_rooting_zeal.rs` (`c3_callbacks_subclasses_proxy_async_iter_weak_and_exceptions_under_zeal_1`, `c3_interrupt_oom_and_drop_under_gc_zeal`, `c3_tail_trim_reclaims_metadata_capacity_after_transient_peak`).

## Evidencia

Mediciones en `benchmarks/results/c3-gc/` con `memory_gc` en `release` bajo `scripts/limit-load.sh` (3 corridas independientes por variante):

| Carga | Antes p50 (µs) | Después (opt-in) p50 (µs) | Antes p95 (µs) | Después (opt-in) p95 (µs) | Pico antes → después |
|---|---:|---:|---:|---:|---:|
| `object-shapes` (5 ciclos) | 520 / 1 315 / 488 | 435 / 584 / 555 | 3 190 / 25 932 / 3 236 | **2 414 / 5 869 / 2 476** | 17 669 026 → 17 669 026 B (0 %) |
| `array-ops` (1 ciclo) | 412 / 440 / 505 | **351 / 528 / 334** | 412 / 440 / 505 | **351 / 528 / 334** | 4 069 443 → 4 069 443 B (0 %) |
| `deltablue` (26 ciclos) | 320 / 321 / 360 | **325 / 288 / 295** | 673 / 494 / 583 | **630 / 468 / 477** | 1 048 573 → 1 048 573 B (0 %) |
| `gc-transient` (5 ciclos) | 214 / 210 / 217 | 215 / 228 / 214 | 285 / 211 / 228 | 332 / 231 / 251 | 1 048 562 → 1 048 562 B (0 %) |
| `gc-retained` (8 ciclos) | 312 / 312 / 310 | 319 / 329 / 310 | 322 / 832 / 493 | 345 / 350 / 770 | 2 088 521 → 2 088 521 B (0 %) |

Nota de variabilidad: los percentiles de cola en `object-shapes` (5 ciclos) y `array-ops` (1 ciclo) son descriptivos (muestra pequeña) y la ejecución intermedia `after-core-*.csv` (con `headroom = 256 KiB` activo) se conserva archivada como evidencia de por qué no se activa por defecto (`peak` `2 088 521 → 2 371 510 B`, +13.5 %).

Memoria viva en reposo idéntica antes y después: Core `68 584 B` (1 ctx), `685 840 B` (10), `3 429 200 B` (50); Nano `27 012 B` (1), `270 120 B` (10), `1 350 600 B` (50).

Las 12 pruebas de `crates/negu-engine/tests/gc_rooting_zeal.rs` pasan en `1.10 s`.

## Consecuencias

- **Más fácil:** menor huella de marcas en `fixed-handles` (`8×`), menor retención de capacidad ociosa tras picos transitorios y política adaptativa opt-in para servicios con datos retenidos grandes.
- **Más difícil / límites:** el recorte de cola exige reconstruir la free-list en los ciclos que encogen la tabla (no ocurre en Nano fijo ni bajo cuarentena `gc_zeal`).
- **Impacto en perfiles:** compartido por Nano, Core y Full sin cambiar la API pública de `HeapConfig` ni la ABI C.
