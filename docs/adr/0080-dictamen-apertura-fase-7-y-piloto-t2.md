# ADR-0080: Dictamen de apertura de Fase 7 y condiciones del piloto T2

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** Puerta de Fase 7 (Entrega 5, Etapa L)
- **Especificación v4.0:** §§05, 13, 19, 21, 23

## Contexto

Antes de iniciar cualquier experimento de generación dinámica de código (T2,
Baseline JIT) en `backends/negu-jit/`, el plan maestro exige emitir un acta
formal que audite las siete condiciones de salida de las Etapas `A`–`K` sobre la
revisión exacta **`cca0f11`** (`ADR-0079`, ampliada en este commit con dos
pruebas adicionales de contrato del piloto en
[`crates/negu-engine/tests/deopt_contract.rs`](../../crates/negu-engine/tests/deopt_contract.rs)).

Este dictamen separa explícitamente la consolidación de los tres perfiles
estables (**Nano**, **Core**, **Full**) de la investigación experimental
**Performance** (Fase 7).

## Opciones consideradas

### Opción A: Dictamen favorable condicionado por plataforma (elegida)

- Abrir la Etapa `M` en `backends/negu-jit/` como investigación experimental
  aislada, con piloto nativo en **Linux x86-64** y presupuesto estricto de
  compilación, memoria ejecutable y metadatos.
- Mantener `has_jit = false` y cero dependencias JIT en Nano, Core, Full y en
  `Cargo.lock` raíz.
- Declarar explícitamente pendientes de hardware nativo las otras cinco filas
  de la matriz multiplataforma (`Linux ARM64`, `Windows x86-64`, `Windows
  ARM64`, `macOS ARM64`, `macOS x86-64`) hasta la Etapa `Q`.

### Opción B: Mantener Fase 7 bloqueada hasta disponer de hardware en las 6 plataformas

- Evita abrir `M` sin réplica física en Windows/macOS/ARM64, pero retrasa sin
  evidencia técnica adicional el diseño del piloto y la comparación de backends
  en Linux x86-64 cuando la propia especificación reserva la validación física
  del JIT nativo a `N`–`Q`.

## Decisión

Se emite un **dictamen FAVORABLE (condicionado por plataforma)** para abrir la
**Etapa `M` (`backends/negu-jit/`)** como investigación experimental en
**Linux x86-64**, bajo los límites y restricciones detallados en la sección de
evidencia.

### Matriz de dictamen por condición (revisión `cca0f11` + `deopt_contract`)

| Condición | Estado | Evidencia exacta (commits, ADRs y archivos) |
| --- | --- | --- |
| **1. Auditoría y uso sostenido** | **Cumplida** | `AU1`–`AU4` (`2d87164`..`755e295`, `ADR-0061`..`ADR-0066`, `ADR-0076`, `ADR-0077`): `3×100k` `await` en `64 MiB` + `100k` en `256 MiB` (`benchmarks/results/au2-await-series.json`), ráfaga de `5 000` promesas (`cli_promises`), `0` abortos por profundidad en pila de `1 MiB` (`audit_au3`), bibliotecas reales `16/17` en TZ local y `17/17` en `TZ=UTC` (`benchmarks/results/i-conformance/libraries-{local,utc}.json`, `0` pérdidas). |
| **2. Semántica estable** | **Cumplida** | `conformance/regression_passlist.txt` **`27 773/27 773`** en Core y Full (`0` pérdidas sobre `23 048`, `0` crashes, `a50babb`/`cca0f11`); `conformance/nano_passlist.txt` **`13 247/13 247`** en Nano (`0` pérdidas sobre `12 812`); `tests/differential/corpus.js` (`73` líneas, `0 B` diff entre `quickjs-ng v0.19.0`, `T0`, `T1`, `AOT-Cranelift`, `AOT-LLVM`); `differential_aot` `4/4` (`cca0f11`); GC-Zeal e interrupciones en T0/T1. |
| **3. Memoria y perfiles** | **Cumplida** | `C4` (`55e89c3`, `ADR-0072`, `FixedNano` con `0` asignaciones globales en barrido `[32..512] KiB`, `benchmarks/results/c4-fixed-nano/sweep.json`, sin certificar placas embebidas físicas); `D4` (`c09ec8f`, `ADR-0071`, `InstalledProgram` generacional + `.nbc` v1.2); densidad Core (`a9b2ed8`, `ADR-0075`, `0 B` IC en reposo, `-224.00 KiB/ctx` en `100` contextos vacíos, `450.80 KiB/ctx` `private_dirty` incremental en `benchmarks/results/g-t1/idle-density.jsonl`); Full en reposo (`29c668e`, `ADR-0078`, `step_hooks`/`#[cold]`, `7/8` pares iguales o más rápidos que `core_idle`, `+2 096 B` en `minimal_host`, `benchmarks/results/j-full/`). |
| **4. Rendimiento defendible** | **Cumplida (Linux x86-64); resto P0 pendiente de hardware** | `8/8` variaciones históricas investigadas con remuestreo (`be5625e`, `ADR-0067`, `benchmarks/results/a4-regressions/summary.json`) y mejoras en `E`–`H` (`ADR-0073`..`ADR-0076`; `benchmarks/results/g-t1/after.json`: `string-build` T1 `12.20 ms`, `object-shapes` T1 `129.69 ms`, `closures` T1 `119.52 ms`, `richards` T1 `1 164 ms`, `deltablue` T1 `1 864 ms`). Réplicas nativas en Windows x86-64 y macOS siguen pendientes de hardware local y se difieren a `Q`. |
| **5. Necesidad real y presupuesto del piloto** | **Cumplida** | Brecha persistente entre T1 y ejecución nativa en código repetitivo (`fibonacci`: `104.55 ms` T1 vs `16.44 ms` AOT LLVM `O2` ≈ `6.36×`; `arithmetic-loop`: `1 202.66 ms` T1 vs `310.01 ms` AOT ≈ `3.88×`; `closures`: `119.52 ms` vs `34.51 ms` ≈ `3.46×`) donde AOT offline no cubre código dinámico (`eval`, scripts y plugins en caliente). Se fijan límites estrictos del piloto más abajo. |
| **6. Transición viable** | **Cumplida** | `deopt_contract.rs` (T0 `capture_deopt_at`/`execute_from_deopt` + `PausedSession` T0/T1) y `full_tools_j.rs` acreditan pausa, GC con raíces vivas, bordes numéricos (`NaN`, `-0`, `Infinity`, desbordamiento `i32`), recursión, interrupción no capturable y el caso de aceptación `"4" + 1 => "41"` con efecto único y presupuesto idéntico al continuo. Revisión del contrato W^X por plataforma incluida abajo. |
| **7. Aislamiento** | **Cumplida** | `Cargo.lock` raíz = `0` dependencias externas; `backends/negu-jit/` separado del workspace raíz; `AGENTS.md §9` prohíbe activar JIT en perfiles por defecto; la selección empírica de backend (`Cranelift` en proceso vs. emisor baseline x86-64 reducido, con T1 como control) queda para Etapa `M`. |

### Presupuesto fijado para el piloto experimental T2 (`M`–`P`)

- `max_code_bytes = 2 MiB` (páginas ejecutables por instancia)
- `max_compiled_functions = 256`
- `max_fn_bytecode_bytes = 4 096 B` y `max_fn_regs = 64`
- `max_metadata_bytes = 4 MiB` (stack maps, tablas PC→nativo y scratch)
- Fallback limpio a T1/T0 ante OOM opcional, denegación de permisos W^X o
  desoptimizaciones repetidas (sin recompilación en bucle).

### Revisión de contrato W^X por plataforma (base para `N`–`Q`)

| Plataforma | Publicación W^X | Sincronización I-cache | Estado actual |
| --- | --- | --- | --- |
| Linux x86-64 | `mmap`/`mprotect` (`RW` → `RX`, nunca `RWX`) | Coherente en hardware | **Piloto (`M`–`P`)** |
| Linux ARM64 | `mmap`/`mprotect` (`RW` → `RX`) | `__builtin___clear_cache` | Pendiente de hardware (`Q`) |
| Windows x86-64 | `VirtualAlloc`/`VirtualProtect` (`RW` → `RX`) | `FlushInstructionCache` | Pendiente de hardware (`Q`) |
| Windows ARM64 | `VirtualAlloc`/`VirtualProtect` (`RW` → `RX`) | `FlushInstructionCache` | Pendiente de hardware (`Q`) |
| macOS ARM64 | `MAP_JIT` + `pthread_jit_write_protect_np` | `sys_icache_invalidate` + prueba sin entitlement | Pendiente de hardware (`Q`) |
| macOS x86-64 | `mmap`/`mprotect` (`MAP_JIT` si hardened runtime) | `sys_icache_invalidate` | Pendiente de hardware (`Q`) |

## Evidencia

- Pruebas añadidas en `crates/negu-engine/tests/deopt_contract.rs`:
  - `pilot_numeric_coercion_and_single_effect_resume_t0_and_t1`: valida
    `"2|3|41|3"` (efecto único sin doble ejecución), `NaN`, `-0`, `Infinity` y
    `2147483647 + 1` con GC y presupuesto idéntico en `capture_deopt_at` (T0) y
    `PausedSession` (T0/T1).
  - `pilot_recursive_and_interrupt_contract_t0_and_t1`: valida recursión
    `fib(8) == 21` con pausa + GC + reanudación e interrupción no capturable
    durante pausa en T0 y T1.
- Cifras archivadas (gitignored): `benchmarks/results/au2-await-series.json`,
  `benchmarks/results/a4-regressions/summary.json`,
  `benchmarks/results/c4-fixed-nano/sweep.json`,
  `benchmarks/results/g-t1/{after.json,idle-density.jsonl}`,
  `benchmarks/results/i-conformance/`, `benchmarks/results/j-full/`,
  `benchmarks/results/k-aot-abi/{k2_footprint.json,k5_package_verify.txt}`,
  `benchmarks/results/fase6_aot/aot_compare.json`.
- Nota metodológica: las mediciones AOT (`fase6_aot`) y T1 (`g-t1`) provienen de
  corridas secuenciales bajo `scripts/limit-load.sh` en `AMD Ryzen 7 7730U`
  (`Linux 7.0.0-56-generic x86_64`, `rustc 1.97.1`); los tiempos absolutos
  entre sesiones sirven como orden de magnitud de la brecha nativo vs.
  intérprete con IC y no sustituyen una comparación A/B emparejada dentro de
  `P`.

## Consecuencias

- Se habilita **Etapa `M`** (diseño y prototipo aislado en
  `backends/negu-jit/`).
- No cambia ningún comportamiento ni tamaño de Nano, Core o Full.
- La validación física multiplataforma queda explícitamente abierta y visible
  hasta completar las seis filas nativas de la Etapa `Q`.
- Cualquier hallazgo en `N`–`P` que muestre ausencia de amortización frente a
  T1 obligará a mantener T2 desactivado o restringido a las clases de carga con
  beneficio medido.
