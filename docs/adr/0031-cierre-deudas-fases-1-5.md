# ADR-0031: Cierre de deudas de Fases 1 a 5, Test262 y comparativa final

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5 (cierre definitivo de deudas Fases 1–5)
- **Especificación v4.0:** secciones 08, 12, 16, 20, 21, 22, 23 y 24

## Contexto

Tras cerrar inicialmente las Fases 1 a 5 (`ADR-0005`–`ADR-0026`), se ejecutó un
ciclo completo de pago de deudas técnicas y de conformidad sin posponer
elementos pertenecientes al alcance de Fases 1 a 5:

- **`ADR-0027` (`778eac4`):** compresión de `ObjectKind` a `16 B`
  (`sizeof(HeapObject) = 80 B`), `OBJECT_HEADER_BYTES` real, restauración de
  opcodes calientes e IC inline con `reload_frame` condicional en T1, carga
  `.nbc` zero-copy vía `Arc<[u8]>` (`Engine::load_nbc_arc`) y actualización de
  la nota de pie T1 en `negu-lab`.
- **`ADR-0028` (`2639437`):** `eval`/`new Function` (con `EvalCompiler`
  inyectado bajo feature `compiler`), campos/métodos/accesores `#privados`,
  brand checks y bloques `static {}`, `WeakRef`/`FinalizationRegistry`,
  `SharedArrayBuffer`/`Atomics` (`Ordering::SeqCst`, cero `unsafe`),
  generadores asíncronos y `for await..of`, `RegExp` extendido (`d`, `v`,
  grupos nombrados, lookbehind acotado, `\p{...}` e índices) y propagación de
  excepciones JS desde callbacks nativos.
- **`ADR-0029` (`a5fd075`):** corrección de `InvalidRegisterIndex` (`argc == 0`
  en `new`), lectura de `.name`/`.message` en `unwind`, `length`/`name` propios
  en funciones, `Boolean.prototype` envoltorio, `Object.prototype.toString` con
  `[Symbol.toStringTag]`, `toLocaleString`, `toFixed`/`toPrecision`/
  `toExponential`, `Object.defineProperty` parcial/no configurable y soporte de
  módulos ES (`Test262ModuleLoader`, `flags: [module]`) en `negu-test262`
  retirando 15 features ya implementadas de `conformance/test262.toml`.
- **`ADR-0030` (`703c7be`):** SDK oficial de Go (`sdk/go/`, `cgo`),
  observabilidad estructurada GC/VM (`GcCycleStats`, `HeapDiagnostics`,
  `Heap::set_gc_hook`, `Observer`, `--trace-gc`/`--profile-json`), paquete
  aislado `fuzz/` con humo determinista `fuzz_smoke.rs` y trabajos
  `verify-go-sdk`/`verify-miri` en CI.

Este ADR publica la medición reproducible completa posterior a esos cuatro
bloques y documenta el estado final auditado de Fases 1 a 5.

## Opciones consideradas

### Opción A: re-medir todas las suites y publicar cifras completas incluyendo comparativa y pendientes de Fase 6 (adoptada)

- Ejecuta `phase3_conformance` en `--release` (incluyendo oráculos pesados),
  `tc39/test262` (`3bdf15a6e251`) en 17 directorios base y 30 ampliados,
  `negu-lab measure` (64/64 series, 4 motores), T0 vs. T1 (`.nbc`, 9 corridas,
  2 warmup) y matriz de tamaños `release`/`release-size`.
- Registra con transparencia tanto las ganancias frente a `ADR-0025` como las
  brechas frente a motores en C/C++ y el trabajo propio de Fase 6+.

### Opción B: citar únicamente los microbenchmarks aislados de `ADR-0027`

- Descartada porque `ADR-0028`–`ADR-0030` modifican el runtime, la biblioteca
  estándar, el compilador y el corredor Test262; publicar cifras anteriores
  incumpliría la disciplina de medición (`AGENTS.md` §7).

## Decisión

Se adopta la **Opción A** y se declaran **cerradas sin deudas pendientes las
Fases 1 a 5**. Solo permanece en abierto el alcance explícito de **Fase 6+**:
backend AOT (`--target native`, decisión `Cranelift` vs. `LLVM`), JIT T3,
`Intl` con CLDR completo y cierre de la brecha restante de conformidad
ECMAScript en Test262.

## Evidencia

Entorno reproducible:

- Commit base medido: `703c7be` (`main`)
- CPU / SO: `AMD Ryzen 7 7730U with Radeon Graphics` (16 hilos),
  `Linux 7.0.0-56-generic x86_64`
- Toolchains: `rustc 1.97.1 (8bab26f4f 2026-07-14)`, `gcc 15.2.0`,
  `g++ 15.2.0`, `Python 3.14.4`, `go1.26.1 linux/amd64`
- Datos crudos locales (ignorados en git):
  `benchmarks/results/fase5_clean_core17.json`,
  `benchmarks/results/fase5_clean_expanded.json`,
  `benchmarks/results/t0_t1_final/` y
  `benchmarks/results/20261225T223141Z_deiver-HP-Laptop-15-fc0xxx/`.

### 1. Evolución `tc39/test262` (`3bdf15a6e251`) — 17 directorios base

| Suite (`core17`) | Fase 3 (`ADR-0015`) | `ADR-0025` | Cerrada (`ADR-0031`) | Delta vs. `ADR-0025` | Delta vs. Fase 3 |
|---|---:|---:|---:|---:|---:|
| Passed | 3 874 | 6 823 | **10 366** | **+3 543 (+51.9%)** | **+6 492 (+167.6%)** |
| Failed | 14 442 | 15 281 | 19 845 | +4 564 | +5 403 |
| Skipped | 12 946 | 9 158 | **1 051** | **−8 107** | **−11 895** |
| Crashed | 0 | 0 | **0** | 0 | 0 |

El aumento en `Failed` corresponde a las **8 107 pruebas antes omitidas** que
ahora se ejecutan realmente al retirar 15 características implementadas de
`conformance/test262.toml` y habilitar `flags: [module]`.

### 2. `tc39/test262` (`3bdf15a6e251`) — Suite ampliada de 30 directorios

Total: **`11 151 passed / 25 383 failed / 1 052 skipped / 0 crashed`**
(frente a `7 480 / 20 025 / 10 081 / 0` en `ADR-0025`: **+3 671 passed**,
**+49.1%**, **−9 029 skipped**, **0 crashed** sobre 37 586 archivos).

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 632 | 2462 | 0 | 0 |
| `built-ins/ArrayBuffer` | 33 | 189 | 0 | 0 |
| `built-ins/BigInt` | 15 | 62 | 0 | 0 |
| `built-ins/Boolean` | 26 | 25 | 0 | 0 |
| `built-ins/DataView` | 77 | 483 | 0 | 0 |
| `built-ins/Error` | 11 | 82 | 0 | 0 |
| `built-ins/Function` | 151 | 358 | 0 | 0 |
| `built-ins/JSON` | 44 | 122 | 0 | 0 |
| `built-ins/Map` | 37 | 170 | 0 | 0 |
| `built-ins/Math` | 149 | 178 | 0 | 0 |
| `built-ins/Number` | 173 | 167 | 0 | 0 |
| `built-ins/Object` | 1113 | 2302 | 0 | 0 |
| `built-ins/Promise` | 151 | 585 | 0 | 0 |
| `built-ins/Proxy` | 68 | 242 | 1 | 0 |
| `built-ins/Reflect` | 21 | 132 | 0 | 0 |
| `built-ins/RegExp` | 274 | 1623 | 0 | 0 |
| `built-ins/Set` | 51 | 333 | 0 | 0 |
| `built-ins/String` | 456 | 782 | 0 | 0 |
| `built-ins/Symbol` | 8 | 90 | 0 | 0 |
| `built-ins/TypedArray` | 16 | 1437 | 0 | 0 |
| `built-ins/WeakMap` | 18 | 123 | 0 | 0 |
| `built-ins/WeakSet` | 16 | 69 | 0 | 0 |
| `language/block-scope` | 40 | 105 | 0 | 0 |
| `language/comments` | 40 | 12 | 0 | 0 |
| `language/expressions` | 3799 | 6417 | 1025 | 0 |
| `language/function-code` | 103 | 114 | 0 | 0 |
| `language/identifiers` | 149 | 119 | 0 | 0 |
| `language/literals` | 246 | 290 | 0 | 0 |
| `language/statements` | 3145 | 6286 | 26 | 0 |
| `language/types` | 89 | 24 | 0 | 0 |
| **Total** | **11151** | **25383** | **1052** | **0** |

### 3. Comparativa interna T0 vs. T1 (`negu benchmark --mode bytecode --runs 9 --warmup 2`)

| Carga (`.nbc`) | T0 mediana (stdev / p95 / p99) | T1 mediana (stdev / p95 / p99) | Factor T0/T1 | Peak heap | GC |
|---|---:|---:|---:|---:|---:|
| `startup.js` | 0.004 ms (0.001 / 0.007 / 0.007) | 0.004 ms (0.001 / 0.007 / 0.007) | ruido (0.95×) | 51 855 B | 0 |
| `fibonacci.js` | 156.822 ms (3.657 / 167.093 / 167.093) | **125.713 ms** (7.315 / 133.622 / 133.622) | **1.25×** | 52 090 B | 0 |
| `arithmetic-loop.js` | 5256.065 ms (107.959 / 5563.115 / 5563.115) | **2927.950 ms** (25.588 / 2982.201 / 2982.201) | **1.80×** | 51 863 B | 0 |
| `string-build.js` | 45.837 ms (0.647 / 46.743 / 46.743) | **26.239 ms** (0.265 / 26.803 / 26.803) | **1.75×** | 5 051 392 B | 3 |
| `array-ops.js` | 984.689 ms (24.546 / 1039.531 / 1039.531) | **707.733 ms** (3.029 / 712.849 / 712.849) | **1.39×** | 4 052 586 B | 1 |
| `object-shapes.js` | 371.101 ms (3.235 / 375.146 / 375.146) | **193.268 ms** (2.223 / 198.947 / 198.947) | **1.92×** | 17 652 161 B | 5 |
| `closures.js` | 356.323 ms (19.841 / 409.687 / 409.687) | **202.506 ms** (3.737 / 213.387 / 213.387) | **1.76×** | 308 246 B | 0 |
| `app-bundle.js` | 0.878 ms (0.004 / 0.882 / 0.882) | **0.864 ms** (0.007 / 0.875 / 0.875) | **1.02×** | 269 556 B | 0 |

### 4. Laboratorio comparativo de 4 motores (`negu-lab measure`, 64/64 series, validación cruzada 8/8)

| Carga (fuente) | Negu (T1 def.) | QuickJS-ng v0.19.0 | MicroQuickJS | Static Hermes |
|---|---:|---:|---:|---:|
| `startup` (n=30) | 1.44 ms (3.86 MiB) | 1.21 ms (3.54 MiB) | 726.6 µs (1.97 MiB) | 3.43 ms (11.84 MiB) |
| `app-bundle` | **7.26 ms** (6.98 MiB) | **7.26 ms** (4.19 MiB) | 17.15 ms (2.71 MiB) | 31.05 ms (17.28 MiB) |
| `object-shapes` | 209.25 ms (**21.26 MiB**) | 101.61 ms (32.64 MiB) | 48.21 ms (32.59 MiB) | 42.32 ms (34.04 MiB) |
| `array-ops` | 719.12 ms (**17.15 MiB**) | 312.40 ms (26.41 MiB) | 389.05 ms (25.47 MiB) | 662.44 ms (20.75 MiB) |
| `closures` | 205.33 ms (4.32 MiB) | 29.47 ms (3.76 MiB) | 23.01 ms (2.10 MiB) | 29.88 ms (12.08 MiB) |
| `fibonacci` | 115.87 ms (3.82 MiB) | 30.97 ms (3.53 MiB) | 25.23 ms (1.93 MiB) | 22.51 ms (11.90 MiB) |
| `string-build` | 32.14 ms (7.44 MiB) | 7.27 ms (3.77 MiB) | 1.219 s (65.71 MiB) | 8.73 ms (14.52 MiB) |
| `arithmetic-loop` | 2.996 s (3.87 MiB) | 226.80 ms (3.51 MiB) | 247.93 ms (1.96 MiB) | 366.70 ms (11.92 MiB) |

| Precompilado (`@nbc`/`@bc`/`@hbc`) | Negu (`@nbc`) | QuickJS-ng (`@bc`) | MicroQuickJS (`@bc`) | Static Hermes (`@hbc`) |
|---|---:|---:|---:|---:|
| `startup` (n=30) | 1.40 ms (3.52 MiB, 326 B) | 1.05 ms (3.43 MiB, 85 B) | 753.6 µs (1.96 MiB, 296 B) | 3.06 ms (9.87 MiB, 342 B) |
| `app-bundle` | 3.00 ms (4.25 MiB, 91 475 B) | 1.82 ms (3.75 MiB, 53 671 B) | 1.05 ms (2.14 MiB, 160 640 B) | 3.20 ms (9.90 MiB, 43 663 B) |
| Compilación `app-bundle` | **6.18 ms** | 8.01 ms | 16.63 ms | 28.96 ms |
| `string-build` | 32.51 ms (7.30 MiB) | 7.45 ms (3.77 MiB) | 1.237 s (65.85 MiB) | 7.96 ms (12.50 MiB) |

Lectura honesta frente a `ADR-0025` y los otros 3 motores:

- **Mejoras respecto a `ADR-0025`:** todas las cargas de Negu mejoraron en
  tiempo (`object-shapes` `260.37 -> 209.25 ms`, `−19.6%`; `app-bundle`
  `8.84 -> 7.26 ms`, `−17.9%`; `closures` `240.33 -> 205.33 ms`, `−14.6%`;
  `startup` `1.61 -> 1.44 ms`, `−10.6%`; `arithmetic-loop` `3.253 -> 2.996 s`,
  `−7.9%`; `array-ops` `767.04 -> 719.12 ms`, `−6.2%`; `string-build`
  `33.64 -> 32.14 ms`, `−4.5%`; `fibonacci` `119.49 -> 115.87 ms`, `−3.0%`).
  En memoria, `object-shapes` cayó de `40.54 MiB` a **`21.26 MiB` (−47.6%)**,
  superando incluso a Fase 3 (`25.64 MiB`), de modo que Negu lidera el menor
  pico RSS de los 4 motores tanto en `object-shapes` como en `array-ops`
  (`17.15 MiB`), y lidera la velocidad de compilación en `app-bundle`
  (`6.18 ms`).
- **Compromisos y brechas vigentes:** frente a `ADR-0025`, el pico RSS de
  `startup` subió ligeramente (`3.67 -> 3.86 MiB`, `+0.19 MiB`) por las nuevas
  primitivas de biblioteca estándar (`WeakRef`, `SharedArrayBuffer`, `Atomics`,
  `eval`, descriptores). En velocidad de bucles interpretados puros
  (`arithmetic-loop`, `closures`, `fibonacci`, `object-shapes`, `array-ops`),
  QuickJS-ng, MicroQuickJS y Static Hermes siguen siendo significativamente más
  rápidos; cerrar esa brecha corresponde al backend nativo/JIT de Fase 6+.

### 5. Matriz de tamaños de artefactos (Linux `x86_64`, `rustc 1.97.1`)

| Configuración | `negu` (CLI) | `libnegu.so` | `libnegu.a` |
|---|---:|---:|---:|
| `release` (default) | 2 105 088 B (2.01 MiB) | 1 997 088 B (1.90 MiB) | 25 983 588 B (24.78 MiB) |
| `release` (`+intl`) | 2 147 896 B (2.05 MiB) | 2 039 968 B (1.95 MiB) | 26 074 786 B (24.87 MiB) |
| `release` (`no-compiler`) | — | 1 391 648 B (1.33 MiB) | 24 337 728 B (23.21 MiB) |
| `release` (`no-compiler +intl`) | — | 1 434 584 B (1.37 MiB) | 24 429 072 B (23.30 MiB) |
| `release-size` (default) | 1 145 328 B (1.09 MiB) | 1 266 376 B (1.21 MiB) | 29 043 690 B (27.70 MiB) |
| `release-size` (`+intl`) | 1 169 168 B (1.12 MiB) | 1 292 552 B (1.23 MiB) | 29 231 656 B (27.88 MiB) |
| `release-size` (`no-compiler`) | — | 961 688 B (939.15 KiB) | 26 683 942 B (25.45 MiB) |
| `release-size` (`no-compiler +intl`) | — | 987 912 B (964.76 KiB) | 26 872 062 B (25.63 MiB) |

El sobrecoste medido de la feature aditiva `intl` en `release-size` es
`+23 840 B` en `negu`, `+26 176 B` en `libnegu.so` y `+26 224 B` sin
compilador.

### 6. Auditoría final

- `phase3_conformance` en `--release`: **4/4** (incluyendo oráculos pesados).
- `cargo test -p negu-engine --features intl`, `--no-default-features` y
  `cargo test -p negu-ffi --no-default-features`: todos en verde.
- `wasm32-unknown-unknown --no-default-features` (con y sin `intl`) y
  `cargo check --workspace --all-targets --target x86_64-pc-windows-msvc`: en
  verde.
- `Cargo.lock`: `0` entradas `source =` (cero dependencias externas).
- `unsafe`: aislado exclusivamente en `crates/negu-ffi/src/abi.rs`.

## Consecuencias

- Las **Fases 1 a 5** quedan cerradas sin deudas pendientes, con trazabilidad
  completa en `ADR-0001`–`ADR-0031`, 4 SDKs oficiales (C/C11, C++17, Python 3 y
  Go), observabilidad GC/VM, fuzzing aislado y `0 crashed` en 37 586 pruebas
  de `tc39/test262`.
- El siguiente paso del roadmap es **Fase 6**: elegir mediante ADR el backend
  AOT (`Cranelift` vs. `LLVM`), evaluar un JIT T3 solo cuando la evidencia lo
  justifique y continuar elevando la conformidad ECMAScript.
