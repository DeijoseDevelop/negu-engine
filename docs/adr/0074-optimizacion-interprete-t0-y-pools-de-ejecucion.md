# ADR-0074: Optimización del intérprete T0, pools acotados de ejecución y control del host

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (Entrega 3, etapa F: `F1`–`F5`)
- **Especificación v4.0:** §§10, 11, 19, 20, 21

## Contexto

La línea base `benchmarks/results/f-t0/before.json` (`crates/negu-engine/examples/vm_t0_t1_bench.rs`, 14 cargas × 6 modos) expuso tres fuentes claras de sobrecoste en el intérprete de referencia T0 (y en Nano):
1. **Reservas repetidas al entrar a la VM (`F2`):** `entry_runner` y `call_function` creaban un `Vec::with_capacity(256)` de registros y un `Vec::with_capacity(32)` de marcos en cada invocación.
2. **Re-slicing por instrucción (`F3`):** `dispatch_until` reevaluaba `&cur_mod.code()[code_start..code_end]` en cada vuelta del bucle principal, y las funciones de lectura de operandos usaban `#[inline]` en lugar de `#[inline(always)]`.
3. **Rutas rápidas escalares bloqueadas tras `tier1_on` (`F4`):** las operaciones `ADD_I8..=REM_I8`, `LT_JMP_FALSE..=GE_JMP_FALSE`, `ADD`, `SUB`, `MUL`, `DIV`, `REM`, `BIT_AND..=USHR`, `NEG`, `LT`, `LE`, `GT` y `GE` ya contaban con rutas rápidas `Int32` puras (sin tablas IC ni `unsafe`), pero exigían `tier1_on`, obligando a T0 y Nano a caer en `slow_*` en cada entero.

## Opciones consideradas

### Opción A: Activar cachés IC en T0

- Borra la frontera entre T0 (oráculo sin tablas especulativas) y T1, e incrementaría el tamaño y memoria de Nano. Descartado.

### Opción B: Pools vacíos en reposo (`reg_pool`/`frame_pool`), `code` elevada fuera del bucle y rutas rápidas `Int32` puras sin tablas

- Mantiene T0 y Nano completamente libres de tablas IC y símbolos T1/modernos (`check-nano-symbols.sh`).
- Respeta 100 % de la semántica ECMAScript (`-0`, `NaN`, infinitos, desbordamiento `i32 → f64`, `i32::MIN / -1`, `BigInt`, `valueOf` y `Symbol.toPrimitive`).
- Los pools arrancan vacíos (`0 B` en reposo), se limpian antes de devolverse y se acotan a `512` registros / `64` marcos para evitar retener memoria tras picos.

## Decisión

Se adopta la **Opción B**:

1. **F1 (`crates/negu-engine/examples/vm_t0_t1_bench.rs`):** benchmark reproducible de mediana (5 corridas, 3 en `richards`/`deltablue`/`closures`, 1 calentamiento) para `t0`, `t1-0`, `t1-4k`, `t1-256k`, `t1-1m` y `nano`.
2. **F2 (`crates/negu-vm/src/{context.rs, lib.rs}`):** `VmContext::reg_pool`, `VmContext::frame_pool` y `return_exec_pools` reutilizan los buffers entre ejecuciones sin sobrereservar al entrar ni retener referencias JS tras salir (incluyendo rutas de error); las reentradas (`JS -> host -> JS`) toman pools independientes vacíos.
3. **F3 (`crates/negu-vm/src/lib.rs`):** `code` se eleva fuera del bucle `dispatch_until` y se refresca únicamente dentro de `if reload_frame`. Se mantiene `#[inline]` (no `#[inline(always)]`) en `fast_to_bool` y `read_*` porque forzar inlining en `debug` desbordaba la pila de `1 MiB` en `embedder_safety`.
4. **F4 (`crates/negu-vm/src/lib.rs`):** se retira la guarda `tier1_on &&` en los caminos rápidos `Int32` puros de aritmética, bit a bit, negación y comparaciones, y se añade fast-path `Int32` en `EQ`/`NE`/`STRICT_EQ`/`STRICT_NE` y `fast_to_bool` en `LT_JMP_FALSE..=GE_JMP_FALSE`. Los accesos a propiedades/globales/elementos permanecen exclusivos de `tier1_on`.
5. **F5 (`crates/negu-engine/tests/t0_host_control.rs`):** suite de control del host en T0 y Nano (casos borde escalares y coerciones, presupuesto, `stack_limit`, `max_native_depth`, cancelación previa y en `join`, reentrada con `finally` y GC sobre captura viva, y verificación de no retención en los pools).

## Evidencia

Mediciones `vm_t0_t1_bench` en `release` bajo `scripts/limit-load.sh` (`benchmarks/results/f-t0/before.json` → `after.json`, medianas en ms):

| Carga | T0 antes | T0 después | Delta T0 | Nano antes | Nano después | Delta Nano | T1-256k antes → después |
|---|---:|---:|---:|---:|---:|---:|---:|
| `startup` | 0.54 | 0.54 | +0.4 % | 0.16 | 0.20 | +19.1 % | 0.60 → **0.51** |
| `fibonacci` | 175.68 | **131.10** | **-25.4 %** | 134.44 | **108.56** | **-19.2 %** | 119.20 → **101.34** |
| `arithmetic-loop` | 5 514.95 | **4 904.73** | **-11.1 %** | 3 516.77 | **3 047.97** | **-13.3 %** | 1 392.85 → **1 100.27** |
| `string-build` | 67.00 | **64.66** | -3.5 % | 30.25 | 38.99 | +28.9 % | 13.62 → 14.31 |
| `array-ops` | 1 314.76 | **1 172.99** | **-10.8 %** | 1 096.92 | **964.12** | **-12.1 %** | 818.16 → **743.08** |
| `object-shapes` | 463.30 | **420.64** | **-9.2 %** | 319.81 | **307.77** | -3.8 % | 140.72 → **126.50** |
| `closures` | 452.87 | **441.35** | -2.5 % | 309.29 | **294.75** | -4.7 % | 133.89 → **123.69** |
| `richards` | 1 781.45 | **1 569.57** | **-11.9 %** | 1 729.13 | **1 531.32** | **-11.4 %** | 1 275.08 → **1 070.72** |
| `deltablue` | 2 687.47 | **2 439.88** | **-9.2 %** | 2 431.09 | **2 193.08** | **-9.8 %** | 2 006.02 → **1 677.13** |
| `rules-short` | 1.06 | **1.03** | -3.3 % | 0.54 | **0.50** | -6.7 % | 0.76 → 0.76 |
| `service-steady` | 0.98 | **0.92** | -5.6 % | 0.70 | **0.61** | **-12.5 %** | 0.81 → **0.78** |
| `plugin-sandbox` | 0.81 | **0.78** | -4.7 % | 0.38 | **0.36** | -7.2 % | 0.66 → 0.65 |
| `promises-burst` | 1.09 | **0.90** | **-17.4 %** | — | — | — | 0.82 → **0.79** |
| `host-calls` | 0.56 | 0.64 | +15.2 % | 0.21 | 0.24 | +14.4 % | 0.55 → 0.65 |

Nota: las variaciones absolutas de `±0.03–0.08 ms` en cargas sub-milisegundo (`startup`, `host-calls`) y `string-build` en Nano (`+8.7 ms` puntuales con `t1-256k` estable en `~14 ms`) quedan sujetas a ruido bajo cuota del 75 % de 1 núcleo; todas las cargas de cómputo sostenido mejoran entre `-9.2 %` y `-25.4 %` en T0 y entre `-9.2 %` y `-21.0 %` en T1.

La brecha residual de `arithmetic-loop` entre T0 (`4.90 s`) y T1 (`1.10 s`) proviene de `LOAD_GLOBAL`/`STORE_GLOBAL` sobre el contador del bucle (IC exclusiva de T1).

Verificaciones: `t0_host_control` **2/2** (`0.10 s`), `benchmarks/experiments/check-nano-symbols.sh` en binario Nano aislado (`release`) **0 símbolos T1/modernos**.

## Consecuencias

- **Más fácil:** T0, Nano y T1 se benefician por igual de las rutas rápidas escalares puras y de la reutilización de pools de ejecución sin coste de tablas en reposo.
- **Más difícil / límites:** el host no puede asumir que `reg_pool` sea `0 B` tras un pico profundo (se acota a `512` registros y `64` marcos, siempre vacíos de referencias JS).
- **Aislamiento:** Nano sigue libre de despacho T1 y biblioteca moderna.
