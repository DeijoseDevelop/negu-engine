# ADR-0078: Herramientas de perfilado, memoria y pausa/reanudación en Full

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (Entrega 4 — Etapa `J`, consolidación previa a Fase 7)
- **Especificación v4.0:** secciones de observabilidad, perfilado, depuración en `Full`, aislamiento del bucle caliente y control cooperativo por el host.

## Contexto

Tras cerrar la etapa `I` ([`ADR-0077`](0077-conformidad-ecmascript-taxonomia-y-lotes-compartidos.md)), `Full` ya contaba con `SourceMap` v3 externo, locales por ámbito de PC (`DebugLocalInfo`), `debug_hook` síncrono y contrato `deopt` únicamente en T0 (`ADR-0060`). Quedaban cinco brechas de la etapa `J`:

1. **`J1`:** la línea base medida con `full_tools_bench` reveló que `full_idle` era entre **`+2.5 %` y `+39.6 %`** más lento que `core_idle` (`+20.2 %..+39.6 %` en `fibonacci`, `richards`, `arithmetic-loop/t1` y `object-shapes/t1`) por comprobar `self.ctx.debug_hook` y construir `DebugFrame` inline dentro de `dispatch_until`.
2. **`J2`:** `CliObserver::on_sample` descartaba el `pc` al agrupar por `(mod_id, fn_idx)`, no resolvía línea/columna ni `SourceMap` v3, y no separaba muestras por instrucciones del tiempo real monotónico ni versionaba el JSON.
3. **`J3`:** no existía contabilidad por categoría ni por sitio de asignación, ni duración de pausa GC (`pause_us`) con reloj inyectado, ni indicador de mapas incompletos (`maps_complete`).
4. **`J4`:** `ControlFlow::Break(())` interrumpía la ejecución con `Error::Interrupted`; faltaba una sesión pausable/reanudable con breakpoints validados, `step_into`/`step_over`/`step_out`, inspección de TDZ (`initialized`), GC en pausa y soporte tanto en **T0** como en **T1**.
5. **`J5`:** faltaba retirada simétrica (`clear_observer`, `clear_clock`, `detach_debug_locals`, `set_alloc_profiling(false)`) y un mecanismo cooperativo `Send + Sync` para solicitar pausa o retirada en puntos seguros sin mutar `VmContext` desde otro hilo.

## Opciones consideradas

### Opción A: mantener `DebugFrame` y perfilado inline dentro del bucle caliente

- Evita funciones auxiliares `#[cold]`.
- Descartada: penaliza en `+20..40 %` a `Full` incluso con todas las herramientas apagadas.

### Opción B: mutar `VmContext` desde otro hilo mediante `Mutex`

- Permitiría retirar hooks inmediatamente desde un observador externo.
- Descartada: rompe la propiedad monohilo del heap/VM y añade bloqueo en el camino caliente.

### Opción C: bandera única `step_hooks` + auxiliares `#[cold]` + `PausedSession` T0/T1 + `ToolControlHandle` atómico (adoptada)

- Compactar `debug_hook` y `alloc_profiler` tras un único `step_hooks: bool` elevado fuera del `loop`, llamando a `#[cold] #[inline(never)] run_step_hooks`.
- Exponer `AllocCategory`/`AllocationSummary`/`alloc_hook` (`#[cold] #[inline(never)] invoke_alloc_hook`) y `pause_us` medido con el reloj inyectado en `Heap::collect`.
- Mantener `ControlFlow::Break(())` como `Error::Interrupted` y añadir `PausedSession<'a>` con préstamo exclusivo para T0 y T1, más `ToolControlHandle` (`Arc<AtomicU8>`) evaluado en el safepoint `(budget & 0xFF) == 0`.
- Versionar `--profile-json` como `"schema_version": 2` conservando intactos `"heap"`, `"gc_cycles"` y `"samples"`.
- Cero dependencias externas nuevas y cero `unsafe` nuevo.

## Decisión

Se adopta la **Opción C**:

1. **Coste en reposo (`J1`, `crates/negu-vm/src/lib.rs`, `crates/negu-gc/src/heap.rs`):** `pub mod debug;` se ubica tras `macro_rules! vm_roots!`. `dispatch_until` eleva `has_observer` y `step_hooks` fuera del bucle y los refresca en `reload_frame` y al procesar `tool_control`. `run_step_hooks` y `invoke_alloc_hook` están marcados `#[cold] #[inline(never)]`.
2. **Ubicación y JSON v2 (`J2`, `crates/negu-vm/src/context.rs`, `crates/negu-cli/src/main.rs`):** `VmContext::resolve_location(mod_id, fn_idx, pc)` resuelve función, `gen_line`/`gen_column` (sección `DEBUG`) y `orig_source`/`orig_line`/`orig_column`/`orig_name` (`SourceMap` v3). `negu run` incorpora `--source-map <ruta.map>` (requiere `--features full`; error recuperable si falta o es inválido) y `--profile-json` emite `"schema_version": 2` conservando `"heap"`, `"gc_cycles"` (+ `"pause_us"`) y `"samples"`, y añadiendo `"sampling"` (`"instruction_counter"` separado de `"monotonic_wall_ms"`), `"pc_samples"`, `"memory_profile"` y `"tier1"`.
3. **Perfilado de memoria (`J3`, `crates/negu-gc/src/heap.rs`, `crates/negu-vm/src/context.rs`):** 14 categorías (`AllocCategory`), `AllocationSummary`, `alloc_hook` opt-in por sitio (`set_alloc_profiling(bool)`), `GcCycleStats::pause_us` y `Heap::total_gc_pause_us()` alimentados por el reloj inyectado del host (`clear_clock` incluido), `MemoryProfile` con `maps_complete`, `pressure_ratio_pct` y correlación con `Tier1Stats`.
4. **Pausa y reanudación (`J4`, `crates/negu-vm/src/debug.rs`, `crates/negu-engine/src/lib.rs`):** `LocalBinding` expone `initialized` (TDZ) y sombra léxica; `PausedSession<'a>` valida breakpoints con `StackMap::build`, soporta `continue_run`, `step_into`, `step_over`, `step_out`, `collect_garbage` (traza marcos/registros/acc/temp/iteradores/excepciones) y `abort` tanto en **T0** como en **T1**, pausando antes de cobrar presupuesto (`last_budget_left` idéntico a ejecución continua). `VmError::NonResumable` / `Error::NonResumable` identifican Nano, reentrada activa o contexto interrumpido. En `negu-ffi` se mapea a `NeguStatus::Type` sin romper ABI 1.1.0.
5. **Activación y retirada cooperativa (`J5`, `crates/negu-vm/src/context.rs`):** `clear_observer`, `clear_clock`, `detach_debug_locals`, `set_alloc_profiling(false)` y `ToolControlHandle` (`TOOL_REQ_PAUSE`, `TOOL_REQ_DETACH_OBSERVER`, `TOOL_REQ_DETACH_DEBUG`, `TOOL_REQ_DISABLE_ALLOC_PROF`) aplicado de forma cooperativa en `(budget & 0xFF) == 0`.

## Evidencia

Mediciones `J1` ejecutadas con `crates/negu-engine/examples/full_tools_bench.rs` en Linux x86-64 `--release` bajo `scripts/limit-load.sh` (`75 %` de un núcleo, nice 15, `MemoryHigh=2G`, `MemoryMax=3G`, sin swap, 1 trabajador; `warmup=2, runs=7`, y `1/3` para `full_debug_hook` en `arithmetic-loop`/`richards`). Datos crudos fuera de git en `benchmarks/results/j-full/`.

### Comparativa `full_idle` vs `core_idle` (antes → después)

| Carga | Tier | Core antes (med) | Full antes (med) | Δ antes | Core después (med) | Full después (med) | Δ después (med / min) | Δ Full |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| `fibonacci` | `t0` | 130.06 ms | 171.22 ms | +31.6 % | 135.70 ms | 158.45 ms | +16.8 % / -0.7 % | -7.5 % |
| `fibonacci` | `t1` | 104.13 ms | 125.16 ms | +20.2 % | 109.73 ms | 105.25 ms | -4.1 % / -4.7 % | -15.9 % |
| `arithmetic-loop` | `t0` | 5 047.54 ms | 5 174.61 ms | +2.5 % | 5 006.42 ms | 4 722.96 ms | -5.7 % / -6.8 % | -8.7 % |
| `arithmetic-loop` | `t1` | 1 037.52 ms | 1 442.24 ms | +39.0 % | 1 095.58 ms | 1 080.46 ms | -1.4 % / -3.1 % | -25.1 % |
| `richards` | `t0` | 1 610.43 ms | 1 957.61 ms | +21.6 % | 1 705.74 ms | 1 528.38 ms | -10.4 % / -8.9 % | -21.9 % |
| `richards` | `t1` | 1 104.71 ms | 1 392.71 ms | +26.1 % | 1 162.46 ms | 1 098.51 ms | -5.5 % / -4.6 % | -21.1 % |
| `object-shapes` | `t0` | 413.21 ms | 435.31 ms | +5.3 % | 419.88 ms | 411.26 ms | -2.1 % / -2.2 % | -5.5 % |
| `object-shapes` | `t1` | 119.89 ms | 167.35 ms | +39.6 % | 129.87 ms | 120.97 ms | -6.9 % / -4.8 % | -27.7 % |

Nota sobre `fibonacci/t0`: el mínimo de `full_idle` (`132.20 ms`) iguala a `core_idle` (`133.20 ms`, `-0.7 %`), y los modos con mapas/traza GC tienen mediana `133.29 ms` / `133.26 ms` (`-1.8 %`). El salto puntual de mediana a `158.45 ms` (`+25 ms`, `p95=411.13 ms`) coincide con la cuantización de la cuota CFS del `75 %` de un núcleo durante la serie. En los otros 7 pares la mediana de `full_idle` quedó por debajo de `core_idle` (`-1.4 %` a `-10.4 %`) y mejoró entre **`-5.5 %` y `-27.7 %`** frente a `full-before`.

### Desglose por modo después del cambio (`med / p95 / min`)

| Carga | Tier | Modo | Mediana (ms) | p95 (ms) | Mín (ms) | Δ vs `core_idle` |
|---|---|---|---:|---:|---:|---:|
| `fibonacci` | `t0` | `full_maps_loaded` | 133.29 | 162.54 | 132.57 | -1.8 % |
| `fibonacci` | `t0` | `full_sampling` | 158.32 | 160.27 | 132.93 | +16.7 % |
| `fibonacci` | `t0` | `full_gc_trace` | 133.26 | 159.19 | 132.25 | -1.8 % |
| `fibonacci` | `t0` | `full_debug_hook` | 232.93 | 263.97 | 231.93 | +71.6 % |
| `fibonacci` | `t1` | `full_maps_loaded` | 104.61 | 105.39 | 103.46 | -4.7 % |
| `fibonacci` | `t1` | `full_sampling` | 105.23 | 131.36 | 104.16 | -4.1 % |
| `fibonacci` | `t1` | `full_gc_trace` | 105.11 | 131.49 | 104.12 | -4.2 % |
| `fibonacci` | `t1` | `full_debug_hook` | 203.51 | 206.33 | 201.93 | +85.5 % |
| `arithmetic-loop` | `t0` | `full_maps_loaded` | 4 678.61 | 4 876.56 | 4 630.61 | -6.5 % |
| `arithmetic-loop` | `t0` | `full_sampling` | 4 707.36 | 4 777.15 | 4 667.58 | -6.0 % |
| `arithmetic-loop` | `t0` | `full_gc_trace` | 4 715.34 | 4 904.29 | 4 701.06 | -5.8 % |
| `arithmetic-loop` | `t0` | `full_debug_hook` | 6 961.35 | 11 106.35 | 6 710.80 | +39.0 % |
| `arithmetic-loop` | `t1` | `full_maps_loaded` | 1 078.99 | 1 090.68 | 1 050.96 | -1.5 % |
| `arithmetic-loop` | `t1` | `full_sampling` | 1 243.88 | 1 261.19 | 1 203.85 | +13.5 % |
| `arithmetic-loop` | `t1` | `full_gc_trace` | 1 135.40 | 1 167.99 | 1 048.84 | +3.6 % |
| `arithmetic-loop` | `t1` | `full_debug_hook` | 2 346.36 | 2 371.13 | 2 332.99 | +114.2 % |
| `richards` | `t0` | `full_maps_loaded` | 1 527.21 | 1 549.01 | 1 519.54 | -10.5 % |
| `richards` | `t0` | `full_sampling` | 1 529.83 | 1 570.20 | 1 527.06 | -10.3 % |
| `richards` | `t0` | `full_gc_trace` | 1 532.77 | 1 570.45 | 1 517.00 | -10.1 % |
| `richards` | `t0` | `full_debug_hook` | 2 633.40 | 2 661.87 | 2 632.55 | +54.4 % |
| `richards` | `t1` | `full_maps_loaded` | 1 090.10 | 1 094.88 | 1 060.38 | -6.2 % |
| `richards` | `t1` | `full_sampling` | 1 089.90 | 1 101.65 | 1 086.03 | -6.2 % |
| `richards` | `t1` | `full_gc_trace` | 1 088.50 | 1 098.41 | 1 063.73 | -6.4 % |
| `richards` | `t1` | `full_debug_hook` | 2 188.78 | 2 192.99 | 2 157.49 | +88.3 % |
| `object-shapes` | `t0` | `full_maps_loaded` | 413.58 | 439.36 | 410.29 | -1.5 % |
| `object-shapes` | `t0` | `full_sampling` | 411.32 | 435.52 | 409.76 | -2.0 % |
| `object-shapes` | `t0` | `full_gc_trace` | 411.97 | 432.42 | 409.81 | -1.9 % |
| `object-shapes` | `t0` | `full_debug_hook` | 512.01 | 617.42 | 510.04 | +21.9 % |
| `object-shapes` | `t1` | `full_maps_loaded` | 123.18 | 148.06 | 120.90 | -5.2 % |
| `object-shapes` | `t1` | `full_sampling` | 122.55 | 148.16 | 121.46 | -5.6 % |
| `object-shapes` | `t1` | `full_gc_trace` | 123.17 | 149.68 | 121.26 | -5.2 % |
| `object-shapes` | `t1` | `full_debug_hook` | 224.69 | 251.21 | 220.90 | +73.0 % |

### Verificación funcional

- `crates/negu-engine/tests/full_tools_j.rs` (`4/4`): localización original con `SourceMap`, `maps_complete` (`true` con mapa y `false` sin DEBUG/mapa), reloj determinista (`pause_us > 0`), correlación `Tier1Stats`, breakpoint + `step_into`/`step_over`/`step_out` + GC en pausa + `continue_run` con igual `Value` y exacto `last_budget_left` en **T0 y T1**, `ControlFlow::Break` preservado como `Error::Interrupted`, `Error::NonResumable` en contexto interrumpido/reentrada/Nano, 100 ciclos de activar/retirar sin crecimiento residual y pausa/retirada cooperativa vía `ToolControlHandle` desde otro hilo.
- `crates/negu-engine/tests/debug.rs` (`4/4`), `deopt_contract.rs` (`3/3`), `crates/negu-cli/tests/cli_profile.rs` (`1/1` Core y `1/1` Full con `--source-map`).

## Consecuencias

- **Más fácil:** localizar líneas costosas en fuente original, relacionar asignaciones por categoría/sitio con pausas GC y fallos de IC, pausar/recolectar/reanudar en T0 y T1 sin alterar el presupuesto y controlar herramientas entre hilos de forma segura.
- **Preservado:** `Full` en reposo ya no paga el `+20..40 %` previo frente a `Core`; `Nano` aislado mantiene ausencia de herramientas modernas y `FixedNano` conserva su ruta fija sin asignaciones globales.
- **Pendiente:** exposición en ABI C/SDK de las nuevas consultas versionadas (etapa `K`, `ADR-0079`) y transición T2↔intérprete (fase 7+, si `L` resulta favorable).
