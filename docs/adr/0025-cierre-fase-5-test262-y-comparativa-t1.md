# ADR-0025: Cierre de Fase 5 — Test262 ampliado, comparativa T1 en negu-lab y auditoría final

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5 (cierre)
- **Especificación v4.0:** secciones 08, 12, 16, 20, 21, 22, 23 y 24

## Contexto

La Fase 5 incorporó el nivel adaptativo T1 y ropes iterativos (`ADR-0020`),
conformidad extendida de capa 1 (`ADR-0021`), biblioteca estándar de capa 2 con
`BigInt`, `RegExp` acotado y *ephemerons* (`ADR-0022`), `Promise`, generadores,
`async`/`await`, módulos ES y feature aditiva `intl` (`ADR-0023`), y evolución
retrocompatible de la ABI C `1.1.0` junto con SDKs oficiales C++17 y Python 3
(`ADR-0024`).

Para cerrar formalmente la puerta de salida de Fase 5 (`AGENTS.md` §5), se
requiere:

1. Ampliar `negu-test262` para ejecutar pruebas `flags: [async]` (`$DONE` +
   `poll_jobs`) y los 13 nuevos directorios de builtins de capa 2 + `Promise`.
2. Re-medir `tc39/test262` (mismo commit fijado `3bdf15a6e251`) tanto en los
   17 directorios base de Fase 3 como en la suite ampliada de 30 directorios,
   con `0 crashed`.
3. Publicar la comparativa reproducible T0 vs. T1, la corrida completa de 4
   motores en `negu-lab` y la matriz de tamaños `release` / `release-size`.
4. Registrar con honestidad tanto mejoras como regresiones y brechas que pasan
   a Fase 6+.

## Opciones consideradas

### Opción A: habilitar Test262 `async` y 30 directorios, corregir cualquier crash real y publicar cifras crudas (adoptada)

- Habilita `flags: [async]` en `conformance/test262-runner/src/main.rs`
  inyectando `$DONE` como función nativa y drenando `poll_jobs`.
- Conserva `dirs` (17 directorios base) junto a `dirs_expanded` (30
  directorios) en `conformance/test262.toml`, retirando de
  `unsupported_features` las 14 características implementadas en Fase 5.
- Publica sin filtros las cifras reales de Test262, `negu-lab` y T0 vs. T1.

### Opción B: mantener omitidos los tests `async` y correr solo los 17 directorios base

- Descartada: ocultaría errores reales en `Promise`, generadores y `async`
  (de hecho, habilitarlos descubrió inmediatamente un bug real de marcos
  huérfanos en `negu-vm`).

## Decisión

Se adopta la **Opción A** y se cierra formalmente la **Fase 5** (`ADR-0020`–
`ADR-0025`).

### Corrección de marcos huérfanos detectada por Test262 ampliado

Al ejecutar `negu-test262` sobre `language/expressions/async-function`,
aparecieron pánicos `index out of bounds` en `crates/negu-vm/src/lib.rs:1907`
(`op::LDA`). La causa raíz estaba en dos puntos gemelos:

1. `crates/negu-vm/src/async_mod.rs` (`resume_generator_raw`): cuando una
   reanudación de generador o función `async` terminaba en `Err` no capturado,
   el `CallFrame` del generador (con `reg_base: 0`) quedaba huérfano encima
   del marco llamador; al restaurar `self.regs = saved_regs` o desenrollar
   desde el llamador, `unwind` truncaba `self.regs` a `0` o `reload_frame`
   recargaba un `frame_size` incompatible. Se corrigió añadiendo
   `self.frames.truncate(stop_depth);` antes de restaurar `self.regs`, y
   propagando `UncaughtException` desde `GEN_NEXT`/`GEN_THROW` mediante
   `self.throw_new_error(...)` para que `try { g.next(); } catch (e) {}` en JS
   capture la excepción limpiamente.
2. `crates/negu-vm/src/lib.rs` (`Runner::invoke_callback`): en error, trunca
   `self.frames.truncate(stop_depth)` y `self.regs.truncate(saved_regs_len)`
   para evitar marcos huérfanos cuando `new Promise(executor)` captura una
   excepción síncrona de `executor`.

Ambos casos quedaron cubiertos con tests de regresión en
`crates/negu-engine/tests/phase5_async_modules_intl.rs`
(`uncaught_throw_in_generator_does_not_corrupt_caller_regs` y
`throw_in_promise_executor_does_not_corrupt_caller_regs`, `8/8 ok`).

## Evidencia

Entorno: `AMD Ryzen 7 7730U` (16 hilos), Linux `x86_64`, kernel
`7.0.0-56-generic`, `rustc 1.97.1`, `gcc 15.2.0`, `g++ 15.2.0`,
`python3 3.14.4`. Datos crudos locales (ignorados en git):
`conformance/results/fase5_core17.json`,
`conformance/results/fase5_expanded.json` y
`benchmarks/results/20261225T180812Z_deiver-HP-Laptop-15-fc0xxx/`.

### 1. `tc39/test262` (`3bdf15a6e251`) — 17 directorios base (Fase 3 vs. Fase 5)

| Métrica | Fase 3 (`ADR-0015`) | Fase 5 (`fase5_core17.json`) | Delta |
|---|---:|---:|---:|
| Passed | 3874 | **6823** | **+2949 (+76.1%)** |
| Failed | 14442 | 15281 | +839 |
| Skipped | 12946 | 9158 | −3788 |
| Crashed | 0 | **0** | 0 |

El aumento en `Failed` refleja que **3788 pruebas antes omitidas** pasaron a
ejecutarse realmente al retirar las 14 características de Fase 5 de
`unsupported_features` y habilitar `flags: [async]`.

### 2. `tc39/test262` (`3bdf15a6e251`) — Suite ampliada de 30 directorios (`fase5_expanded.json`)

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 613 | 2481 | 0 | 0 |
| `built-ins/ArrayBuffer` | 33 | 177 | 12 | 0 |
| `built-ins/BigInt` | 14 | 63 | 0 | 0 |
| `built-ins/Boolean` | 20 | 31 | 0 | 0 |
| `built-ins/DataView` | 64 | 457 | 39 | 0 |
| `built-ins/Error` | 8 | 85 | 0 | 0 |
| `built-ins/Function` | 50 | 444 | 15 | 0 |
| `built-ins/JSON` | 38 | 128 | 0 | 0 |
| `built-ins/Map` | 35 | 171 | 1 | 0 |
| `built-ins/Math` | 147 | 180 | 0 | 0 |
| `built-ins/Number` | 149 | 191 | 0 | 0 |
| `built-ins/Object` | 994 | 2418 | 3 | 0 |
| `built-ins/Promise` | 136 | 600 | 0 | 0 |
| `built-ins/Proxy` | 65 | 244 | 2 | 0 |
| `built-ins/Reflect` | 21 | 132 | 0 | 0 |
| `built-ins/RegExp` | 186 | 850 | 861 | 0 |
| `built-ins/Set` | 50 | 333 | 1 | 0 |
| `built-ins/String` | 414 | 818 | 6 | 0 |
| `built-ins/Symbol` | 7 | 91 | 0 | 0 |
| `built-ins/TypedArray` | 15 | 1431 | 7 | 0 |
| `built-ins/WeakMap` | 16 | 125 | 0 | 0 |
| `built-ins/WeakSet` | 15 | 70 | 0 | 0 |
| `language/block-scope` | 40 | 86 | 19 | 0 |
| `language/comments` | 39 | 12 | 1 | 0 |
| `language/expressions` | 2351 | 4198 | 4692 | 0 |
| `language/function-code` | 73 | 144 | 0 | 0 |
| `language/identifiers` | 134 | 74 | 60 | 0 |
| `language/literals` | 226 | 254 | 56 | 0 |
| `language/statements` | 1440 | 3711 | 4306 | 0 |
| `language/types` | 87 | 26 | 0 | 0 |
| **Total** | **7480** | **20025** | **10081** | **0** |

### 3. Comparativa interna T0 vs. T1 (`negu benchmark --mode bytecode --runs 9 --warmup 2`)

Ejecutada en el mismo binario `target/release/negu` sin contención de CPU:

| Carga (`.nbc`) | T0 mediana (stdev) | T1 mediana (stdev) | Factor T0/T1 | Peak heap | GC |
|---|---:|---:|---:|---:|---:|
| `app-bundle.js` | 0.814 ms (0.023) | 0.814 ms (0.244) | 1.00× | 156885 B | 0 |
| `arithmetic-loop.js` | 5831.246 ms (307.770) | **3814.278 ms** (255.745) | **1.53×** | 21760 B | 0 |
| `array-ops.js` | 1084.959 ms (130.547) | **767.095 ms** (28.978) | **1.41×** | 4022331 B | 1 |
| `closures.js` | 377.763 ms (29.750) | **224.509 ms** (2.041) | **1.68×** | 173984 B | 0 |
| `fibonacci.js` | 154.396 ms (9.628) | **118.553 ms** (21.450) | **1.30×** | 21880 B | 0 |
| `negu-suma.js` | 0.002 ms (0.000) | 0.002 ms (0.001) | 1.00× | 21744 B | 0 |
| `object-shapes.js` | 383.722 ms (21.987) | **235.569 ms** (13.349) | **1.63×** | 14422010 B | 4 |
| `startup.js` | 0.003 ms (0.000) | 0.004 ms (0.001) | ruido | 21752 B | 0 |
| `string-build.js` | 41.621 ms (0.411) | **26.895 ms** (0.444) | **1.55×** | 5021289 B | 3 |

### 4. Comparativa de 4 motores (`negu-lab measure`, 64/64 series, validación cruzada 8/8)

Nota metodológica: el texto de nota al pie de `negu-lab` sigue diciendo
"T0", pero `negu run` ejecuta por defecto `ExecutionTier::T1` desde `ADR-0020`.
Todas las salidas fueron idénticas entre los 4 motores y ambos modos (0 fallos).

| Carga (fuente) | Negu (T1 def.) | QuickJS-ng v0.19.0 | MicroQuickJS | Static Hermes |
|---|---:|---:|---:|---:|
| `startup` (n=30) | 1.61 ms (3.67 MiB) | 1.41 ms (3.58 MiB) | 813.3 µs (1.96 MiB) | 3.96 ms (11.87 MiB) |
| `app-bundle` | 8.84 ms (6.72 MiB) | 7.97 ms (4.21 MiB) | 17.97 ms (2.78 MiB) | 34.81 ms (17.10 MiB) |
| `object-shapes` | 260.37 ms (40.54 MiB) | 119.70 ms (32.55 MiB) | 54.83 ms (32.58 MiB) | 46.67 ms (33.93 MiB) |
| `array-ops` | 767.04 ms (**16.96 MiB**) | 343.03 ms (26.42 MiB) | 430.86 ms (25.51 MiB) | 713.12 ms (20.70 MiB) |
| `closures` | 240.33 ms (4.29 MiB) | 32.33 ms (3.85 MiB) | 23.87 ms (2.10 MiB) | 31.15 ms (12.03 MiB) |
| `fibonacci` | 119.49 ms (3.68 MiB) | 35.18 ms (3.50 MiB) | 25.57 ms (1.97 MiB) | 27.91 ms (11.78 MiB) |
| `string-build` | 33.64 ms (7.46 MiB) | 10.83 ms (3.84 MiB) | 1.442 s (65.85 MiB) | 9.95 ms (14.53 MiB) |
| `arithmetic-loop` | 3.253 s (3.68 MiB) | 261.93 ms (3.55 MiB) | 273.01 ms (1.96 MiB) | 420.27 ms (11.89 MiB) |

| Precompilado (`@nbc`/`@bc`/`@hbc`) | Negu (`@nbc`) | QuickJS-ng (`@bc`) | MicroQuickJS (`@bc`) | Static Hermes (`@hbc`) |
|---|---:|---:|---:|---:|
| `startup` (n=30) | 1.58 ms (3.33 MiB, 326 B) | 1.35 ms (3.38 MiB, 85 B) | 774.1 µs (1.97 MiB, 296 B) | 3.59 ms (9.85 MiB, 342 B) |
| `app-bundle` | 3.22 ms (4.18 MiB, 91475 B) | 1.96 ms (3.80 MiB, 53671 B) | 1.28 ms (2.14 MiB, 160640 B) | 3.73 ms (9.78 MiB, 43663 B) |
| Compilación `app-bundle` | **7.31 ms** | 7.51 ms | 19.05 ms | 36.51 ms |
| `string-build` | 34.70 ms (7.12 MiB) | 9.87 ms (3.78 MiB) | 1.478 s (65.89 MiB) | 9.38 ms (12.47 MiB) |

Lectura honesta frente a Fase 3 (`ADR-0015`):

- **Mejoras grandes:** `string-build` pasa de `1.127 s` a `33.64 ms`
  (**33.5×** en fuente; **21.2×** en `@nbc`), `fibonacci` baja de `166.87 ms`
  a `119.49 ms` (**1.40×**), y `array-ops` mantiene el menor pico RSS de los
  4 motores (`16.96 MiB`).
- **Regresiones honestas a atacar en Fase 6:** `startup` sube de `1.10 ms` /
  `2.81 MiB` a `1.61 ms` / `3.67 MiB` por el bootstrap de capa 2;
  `object-shapes` sube de `192.48 ms` / `25.64 MiB` a `260.37 ms` /
  `40.54 MiB` por el mayor tamaño de `ObjectKind` (variantes de capa 2,
  `Promise` y `Generator` sin `Box`); y `arithmetic-loop` / `closures` suben
  en tiempo base respecto a Fase 3 (`2.696 s -> 3.253 s`, `198.66 ms ->
  240.33 ms`) por la mayor indirección del intérprete y tamaño de estructuras,
  aunque T1 sí acelera **1.30×–1.68×** sobre T0 en el mismo binario.

### 5. Tamaños de artefactos (Linux x86_64, `rustc 1.97.1`)

| Artefacto | `release` (`panic=unwind`) | `release-size` (`panic=abort`) |
|---|---:|---:|
| `negu` (CLI, `intl=off`) | 1 894 904 B (1.81 MiB; `text+data+bss`: 1554 KiB) | 1 053 824 B (1.00 MiB, `ADR-0023`) |
| `negu` (CLI, `intl=on`) | — | 1 080 192 B (1.03 MiB; `+26 368 B`) |
| `libnegu.so` (`compiler=on`) | 1 801 120 B (1.72 MiB) | 1 178 392 B (1.12 MiB) |
| `libnegu.so` (`compiler=off`) | 1 284 128 B (1.22 MiB) | 902 400 B (881.25 KiB) |

## Consecuencias

- **Fase 5 queda cerrada** con cero dependencias externas, núcleo `#![no_std]`
  verificado en `wasm32-unknown-unknown` (con y sin `intl`), `unsafe`
  confinado exclusivamente a `crates/negu-ffi/src/abi.rs`, ABI C `1.1.0`
  retrocompatible, SDKs oficiales C++17 y Python 3, y `0 crashed` en 37 586
  archivos de `tc39/test262`.
- **Pendientes explícitos para Fase 6+:** backend AOT (`Cranelift` vs. `LLVM`,
  decisión abierta en `AGENTS.md` §4), optimización de `ObjectKind` (`Box` de
  variantes frías) y `bootstrap` perezoso para recuperar RSS/arranque de Fase
  3, `Intl` con CLDR completo (si algún embedder lo requiere), `WeakRef` /
  `FinalizationRegistry`, `SharedArrayBuffer` / `Atomics`, campos y métodos
  privados de clase, `eval` / `new Function` y soporte de módulos ES en el
  harness Test262.
