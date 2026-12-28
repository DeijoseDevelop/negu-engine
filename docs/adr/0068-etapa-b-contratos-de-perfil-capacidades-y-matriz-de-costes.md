# ADR-0068: contratos de perfil, capacidades y matriz de costes (Etapa B)

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Etapa B (`B1`–`B4`, cierre de la Entrega 1), previa a Fase 7
- **Especificación v4.0:** §§7, 16, 18, 21, 23

## Contexto

`ProfileSpec::supports_fixed_heap` no distingue entre tablas de handles fijas y un búfer único completamente estático (objetivo de la Etapa C), y tampoco separa el contrato de producto de las capacidades efectivamente compiladas ni de la configuración viva de un contexto. Además, para planificar las Entregas 2–4 se necesita medir el coste marginal real de cada feature con un host mínimo idéntico y comparar los niveles de optimización `2`, `3`, `s` y `z` (con `unwind` y `abort`).

## Opciones consideradas

### Opción A: ampliar `ProfileSpec` y alterar los constructores o la ABI C

- Rompería el carácter estático de `ProfileSpec` (contrato de producto) y forzaría cambios en integradores existentes.
- Descartada.

### Opción B: añadir consultas ortogonales (`FixedHeapStatus`, `CompiledCapabilities`, `ContextCapabilities`) y `minimal_host`

- **`crates/negu-vm/src/context.rs`:** getters `has_clock`, `has_random`, `has_debug_hook`, `has_observer`, `execution_tier`, `ic_budget_bytes`, `heap_limit_bytes`, `max_jobs` y `max_modules`.
- **`crates/negu-engine/src/lib.rs`:**
  - `FixedHeapStatus { DynamicOnly, FixedHandleTablesOnly, FullFixedBuffer }`.
  - `CompiledCapabilities` + `pub const fn compiled_capabilities() -> CompiledCapabilities`.
  - `ContextCapabilities` + `Engine::context_capabilities(&self, ctx: &VmContext)` + `Nano::capabilities(&self)`.
  - Se conservan intactos `Profile`, `ProfileSpec`, todos los constructores existentes y la ABI C (`negu.h`).
- **`crates/negu-cli/src/main.rs`:** `negu --profiles` enumera contratos de producto (`[jit=no]`, `Performance` reservado) y capacidades compiladas reales (incl. `fixed_heap`).
- **`crates/negu-engine/tests/profiles.rs`:** verifica `compiled_capabilities()`, `Engine::context_capabilities`, `Nano::capabilities()`, coexistencia `nano` + `core` y `Performance` sin JIT.
- **`crates/negu-engine/tests/gc_rooting_zeal.rs`:** se añade `#![cfg(feature = "compiler")]` detectado por la matriz B3 sin compilador.
- **`crates/negu-engine/examples/minimal_host.rs` + `benchmarks/experiments/profile-sizes.py`:** host mínimo idéntico compilable con y sin `compiler`/`nano`/`full`/`intl`/`fixed-handles`/`aot-hooks`. Valida paridad `.nbc` con y sin `DEBUG` (incl. rechazo controlado `ReferenceError: Promise is not defined` en `promises-burst.js` en Nano).

## Decisión

Se adopta la **Opción B**.

## Evidencia

### B3 — Matriz de features

- **`wasm32-unknown-unknown` (`--no-default-features`):** `7/7` en verde (`""`, `nano`, `fixed-handles`, `full`, `intl`, `debug`, `aot-hooks`).
- **Nativo:** `negu-engine --no-default-features`, `minimal_host` (`nano` aislado), `fixed_handles` (`--features fixed-handles`), `profiles` + `debug` + `deopt_contract` (`--features nano,full`), `profiles` (`--features aot-hooks,nano`), `negu-engine --features intl`, `verifier_fuzz`, `nano` release aislado + `check-nano-symbols.sh` (0 símbolos de T1, capa 2 ni `unicode_norm`) y `negu --profiles`.

### B4 — Costes marginales y `opt-level` (`benchmarks/results/b4-profile-costs/sizes.json`, Linux x86-64)

- **Artefactos `release-size` (LTO fat, `cgu=1`, stripped, `panic=abort`):**
  - `negu` Core CLI: `1 682 616 B`; `negu` Full CLI: `1 685 176 B`; ejemplo `nano`: `730 232 B`.
  - `libnegu.so`: `1 782 160 B`; `libnegu.a`: `32 208 666 B`.
- **Host mínimo idéntico (`minimal_host`, `release-size`):**

| Variante | Tamaño (B) | Delta marginal |
|---|---:|---:|
| `nano` | 730 280 | base Nano |
| `nano-fixed-handles` | 730 280 | +0 B |
| `runtime-only` (`--no-default-features`) | 1 161 168 | base Core sin compilador |
| `core` | 1 562 136 | +400 968 B vs `runtime-only` |
| `core-intl` | 1 587 496 | +25 360 B vs `core` |
| `full` | 1 564 232 | +2 096 B vs `core` |
| `full-intl` | 1 589 624 | +25 392 B vs `full` |
| `core-aot-hooks` | 1 590 320 | +28 184 B vs `core` |

- **Comparativa `opt-level` en `minimal_host` (LTO fat, `cgu=1`, stripped):**

| Nivel / pánico | `nano` (B) | `core` (B) |
|---|---:|---:|
| `2` / `unwind` | 898 888 | 2 123 240 |
| `2` / `abort` | 881 824 | 2 044 168 |
| `3` / `unwind` | 930 664 | 2 179 008 |
| `3` / `abort` | 911 928 | 2 106 184 |
| `s` / `unwind` | 807 288 | 1 790 704 |
| `s` / `abort` | 784 128 | 1 692 616 |
| `z` / `unwind` | 754 896 | 1 664 208 |
| `z` / `abort` | 730 280 | 1 562 136 |

- **Paridad `.nbc` (`debug` y `compact`):** `17/17` cargas validadas (`16/17` `ok/ok` en Nano + `promises-burst.js` rechazado limpiamente con `ReferenceError: Promise is not defined`).
- **Las 5 puertas de `AGENTS.md §6`** y `check-nano-symbols.sh` en verde.

## Consecuencias

- API, `negu --profiles`, pruebas y documentación reflejan con precisión qué está compilado y qué está activo en cada contexto, sin presentar el heap de Nano como un búfer totalmente estático hasta completar las Etapas C y D.
- Queda fijada la línea base de tamaños (`minimal_host`, CLI, FFI y niveles `2`/`3`/`s`/`z`) para evaluar las optimizaciones de las Entregas 2–4.
- `Performance` permanece reservado sin JIT hasta la decisión de la Etapa L.
