# ADR-0067: laboratorio de fases, aislamiento de regresiones, densidad y Test262 por perfil (Etapa A)

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Etapa A (`A1`–`A7`), previa a Fase 7
- **Especificación v4.0:** §§20, 21, 22, 23

## Contexto

Antes de abordar optimizaciones de memoria, bytecode, compilador o VM (Entregas 2–4), el plan maestro exige congelar una referencia reproducible tras la auditoría prioritaria (`ADR-0061`..`ADR-0066`), separar fases del ciclo de vida, aislar las ocho subidas de mediana observadas entre `d8b6302` y `ADR-0059` (`docs/laboratorio-0059.md`), medir densidad hasta `1 000` contextos, ampliar la suite con escenarios realistas y proteger Test262 por perfil (`nano`, `core`, `full`).

## Opciones consideradas

### Opción A: depender únicamente de tiempos totales de proceso y de una sola lista de Test262 para Core

- No separa compilación/verificación/instalación/ejecución/destrucción, mezcla regresiones de compilador y de runtime, carece de contabilidad PSS/`Private_Dirty` para multi-instancia y deja desprotegido el subconjunto de Nano.
- Descartada.

### Opción B: ampliar el laboratorio y el corredor Test262 manteniendo cero dependencias externas

- **A2 (fases y memoria):** se añade `crates/negu-engine/examples/phase_bench.rs`, `SmapsRollup` (`/proc/<pid>/smaps_rollup`) en `benchmarks/lab/src/measure.rs` y el subcomando `negu-lab phases`. Las métricas no disponibles en un modo (`encode_ns` separado, `reserved_capacity_bytes` en modo dinámico) se emiten explícitamente como `null`.
- **A3 (referencia post-AU):** se preservan por separado la referencia pre-AU (`benchmarks/results/a1-baseline-9cbfc31/`) y la referencia post-AU (`benchmarks/results/a3-post-au/`), cubriendo las `10` cargas base en `negu-nano` (T0 `.nbc`), `negu` Core (T0/T1), `negu-full` (T0/T1) y AOT (`llvm` + `cranelift`, salidas validadas).
- **A4 (aislamiento pareado A/B):** se ejecutan experimentos intercalados (IC 95 % por bootstrap, `2 000` remuestreos, semilla fija `42`) usando worktrees temporales para `d8b6302`, `592fdb8` y `62870e3` más HEAD Core vs Full, sobre artefactos `.nbc` fijos archivados en `benchmarks/results/a4-regressions/artifacts/`.
- **A5 (densidad `1..1000`):** se extiende `crates/negu-engine/examples/multi_instance.rs` con modos `empty-proc`, `empty`, `shared` y `separate`, lectura de `/proc/self/smaps_rollup` tras ejecución, GC y `drop`, `--two-cycles` y parada preventiva si `MemAvailable < 4 GiB` o `< 20 %`.
- **A6 (escenarios extendidos y GC):** se añaden 6 cargas deterministas validadas frente a `quickjs-ng v0.19.0` (`rules-short`, `json-roundtrip`, `host-calls`, `promises-burst`, `plugin-sandbox`, `service-steady`), `--suite base|extended` en `negu-lab` y escenarios `gc-transient`/`gc-retained` en `crates/negu-engine/examples/memory_gc.rs`.
- **A7 (Test262 por perfil):** se añade feature aditiva `full` y `--profile nano|core|full` (incluyendo `--check-passlist`) en `conformance/test262-runner`.

## Decisión

Se adopta la **Opción B**. Las mediciones se realizaron en Linux x86-64 (`Ryzen 7 7730U`, `rustc 1.97.1`, `GCC 15.2.0`) bajo `scripts/limit-load.sh` (`75 %` de un núcleo, `nice 15`, `MemoryHigh=2 GiB`, `MemoryMax=3 GiB`, sin swap, 1 trabajador).

## Evidencia

### A2 — Fases destacadas (`Core T1`, `benchmarks/results/a3-post-au/phases/core-t1/phases.json`)

| Carga | Comp+cod | Verif | Install | 1ª resp | Estable | Destroy | `.nbc` | Vivo | IC | PSS | `Private_Dirty` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `startup` | 80 µs | 6 µs | 621 µs | 0.02 ms | 0.01 ms | 64 µs | 266 B | 68 720 B | 262 144 B | 3 124 KiB | 872 KiB |
| `arithmetic-loop` | 92 µs | 9 µs | 672 µs | 1 498.12 ms | 1 502.51 ms | 172 µs | 343 B | 68 728 B | 262 144 B | 3 092 KiB | 884 KiB |
| `object-shapes` | 137 µs | 13 µs | 600 µs | 177.92 ms | 176.82 ms | 1 179 µs | 602 B | 17 669 026 B | 262 144 B | 21 408 KiB | 19 180 KiB |
| `app-bundle` | 6 883 µs | 313 µs | 493 µs | 0.53 ms | 0.50 ms | 93 µs | 69 004 B | 313 545 B | 262 144 B | 5 956 KiB | 3 744 KiB |
| `richards` | 23 427 µs | 92 µs | 568 µs | 1 303.19 ms | 1 304.70 ms | 256 µs | 6 506 B | 395 144 B | 262 144 B | 3 640 KiB | 1 428 KiB |
| `deltablue` | 1 660 µs | 75 µs | 583 µs | 2 019.69 ms | 2 035.30 ms | 252 µs | 12 083 B | 428 122 B | 262 144 B | 4 864 KiB | 2 404 KiB |

### A3 — 10 cargas base post-AU (`@nbc`, medianas en ms, `benchmarks/results/a3-post-au/`)

| Carga | Nano T0 | Core T0 | Full T0 | Core T1 | Full T1 | AOT LLVM | AOT Cranelift |
|---|---:|---:|---:|---:|---:|---:|---:|
| `startup` | 1.28 | 1.86 | 2.19 | 2.06 | 1.86 | 1.90 | 1.88 |
| `fibonacci` | 147.04 | 181.38 | 211.54 | 124.31 | 144.59 | 14.69 | 16.05 |
| `arithmetic-loop` | 3 566.08 | 5 676.55 | 6 317.75 | 1 574.28 | 1 699.38 | 433.85 | 515.07 |
| `string-build` | 31.66 | 70.56 | 79.84 | 20.00 | 20.17 | 11.70 | 12.26 |
| `array-ops` | 1 089.49 | 1 349.87 | 1 665.16 | 925.94 | 973.76 | 816.55 | 841.00 |
| `object-shapes` | 324.49 | 475.69 | 567.99 | 183.50 | 198.35 | 110.40 | 114.55 |
| `closures` | 295.56 | 446.67 | 525.85 | 154.14 | 179.75 | 48.70 | 48.82 |
| `app-bundle` | 2.61 | 3.99 | 3.90 | 3.44 | 3.28 | 3.18 | 4.11 |
| `richards` | 1 627.36 | 1 936.10 | 2 338.40 | 1 350.04 | 1 486.65 | 831.81 | 885.35 |
| `deltablue` | 2 341.76 | 3 228.82 | 3 156.27 | 2 065.69 | 2 353.01 | 1 175.34 | 1 249.63 |

### A4 — Aislamiento pareado de las 8 subidas de mediana (`d8b6302` → `ADR-0059`, `benchmarks/results/a4-regressions/summary.json`)

- **Par A:** `d8b6302` vs `592fdb8` sobre `w_ref55.nbc` (`ADR-0056..0058` / raíces GC).
- **Par B:** `592fdb8` vs `62870e3` sobre `w_ref55.nbc` (runtime `ADR-0059` / IC heredada de 2 receptores).
- **Par C:** `w_ref55.nbc` vs `w_0059.nbc` en `62870e3` (codegen fusionado `ADR-0059`).
- **Par D:** `w_head.nbc` en HEAD Core vs HEAD Full (coste de `full`/`debug`).

| Carga | Clasificación | Total (`d8b6302`→`62870e3`) | IC 95 % (ms) | Par A | Par B | Par C | Par D (Full) |
|---|---|---:|---:|---:|---:|---:|---:|
| `startup` | explicado: `ADR-0056..0058/GC-roots` | +15.83 % | [0.19, 0.51] | +26.66 % (up) | −2.05 % (ns) | −2.31 % (ns) | +2.34 % (ns) |
| `string-build` | reproducido | +73.58 % | [0.99, 26.40] | −3.66 % (ns) | −41.02 % (ns) | −1.59 % (ns) | +6.84 % (up) |
| `array-ops` | incierto | +0.77 % | [−27.03, 43.49] | +11.28 % (up) | +1.53 % (ns) | −7.93 % (down) | +7.69 % (up) |
| `object-shapes` | contradicho | −4.75 % | [−22.68, −0.08] | −6.55 % (ns) | +1.92 % (ns) | −4.26 % (down) | +6.16 % (up) |
| `closures` | incierto | −3.98 % | [−28.92, 14.19] | −0.42 % (ns) | +0.56 % (ns) | −8.00 % (ns) | +10.18 % (up) |
| `app-bundle` | reproducido | +33.28 % | [0.74, 1.53] | +11.31 % (ns) | +7.90 % (ns) | −16.84 % (ns) | −7.43 % (ns) |
| `richards` | incierto | +1.08 % | [−90.53, 176.94] | −1.32 % (ns) | +7.38 % (up) | +3.54 % (ns) | +11.63 % (up) |
| `deltablue` | explicado: `ADR-0059-runtime/IC2` | +4.48 % | [50.87, 136.55] | −3.48 % (ns) | +4.55 % (up) | +0.27 % (ns) | +13.69 % (up) |

En **6 de las 8** cargas, `Full` (sin hooks activos) añade entre `+6.16 %` y `+13.69 %` estadísticamente significativos respecto a `Core` sobre idéntico `.nbc`, superando el margen objetivo de `5 %` propuesto para investigar en la Etapa J.

### A5 — Densidad `1..1000` contextos (`benchmarks/results/a5-density/density.jsonl`)

Base de proceso vacío (`empty-proc`): RSS `2 632 KiB`, PSS `864 KiB`, `Private_Dirty` `180 KiB`.

| Modo | `N` | Ciclo 1 (ms) | Heap medio/ctx | Δ`Private_Dirty` tras GC | Incremental/ctx | Δ tras `drop` | Δ tras `drop` ciclo 2 |
|---|---:|---:|---:|---:|---:|---:|---:|
| `empty` | 1 | 1.0 | 68 584 B | 696 KiB | 696.0 KiB | 468 KiB | 812 KiB |
| `empty` | 10 | 8.5 | 68 584 B | 6 768 KiB | 676.8 KiB | 4 488 KiB | 6 980 KiB |
| `empty` | 100 | 116.1 | 68 584 B | 67 480 KiB | 674.8 KiB | 44 684 KiB | 67 488 KiB |
| `empty` | 1 000 | 1 130.1 | 68 584 B | 674 684 KiB | 674.7 KiB | 445 724 KiB | 669 484 KiB |
| `shared` | 1 | 1.4 | 313 545 B | 3 572 KiB | 3 572.0 KiB | 3 572 KiB | 3 572 KiB |
| `shared` | 10 | 15.0 | 313 545 B | 11 308 KiB | 1 130.8 KiB | 9 644 KiB | 12 084 KiB |
| `shared` | 100 | 228.4 | 313 545 B | 107 832 KiB | 1 078.3 KiB | 87 448 KiB | 116 104 KiB |
| `shared` | 1 000 | 2 274.3 | 313 545 B | 1 072 904 KiB | 1 072.9 KiB | 865 112 KiB | 1 156 064 KiB |
| `separate` | 1 | 1.7 | 313 545 B | 3 576 KiB | 3 576.0 KiB | 3 576 KiB | 3 576 KiB |
| `separate` | 10 | 19.1 | 313 545 B | 12 568 KiB | 1 256.8 KiB | 10 904 KiB | 13 352 KiB |
| `separate` | 100 | 290.9 | 313 545 B | 120 424 KiB | 1 204.2 KiB | 100 040 KiB | 128 936 KiB |
| `separate` | 1 000 | 2 793.6 | 313 545 B | 1 198 892 KiB | 1 198.9 KiB | 990 648 KiB | 1 284 988 KiB |

Compartir `Arc<VerifiedModule>` ahorra `126.0 KiB/ctx` (`~126 MiB` en `1 000` contextos). Cada contexto Core vacío retiene `262 144 B` (`256 KiB`) por la reserva inicial ansiosa de `Tier1State` (`ic_bytes` en A2), dato clave para la Etapa G2.

### A6 — Suite extendida y GC transitorio/retenido (`benchmarks/results/a6-extended/`)

| Carga | Core T1 (fuente) | Full T1 (fuente) | QuickJS-ng v0.19.0 |
|---|---:|---:|---:|
| `rules-short` | 2.59 ms / 4 794 KiB | 2.37 ms / 4 878 KiB | 1.40 ms / 3 440 KiB |
| `json-roundtrip` | 2.61 ms / 4 898 KiB | 2.55 ms / 5 192 KiB | 1.67 ms / 3 680 KiB |
| `host-calls` | 2.34 ms / 4 708 KiB | 2.03 ms / 4 890 KiB | 1.40 ms / 3 432 KiB |
| `promises-burst` | 2.64 ms / 5 122 KiB | 2.47 ms / 5 336 KiB | 1.64 ms / 3 572 KiB |
| `plugin-sandbox` | 2.50 ms / 4 874 KiB | 2.37 ms / 5 050 KiB | 1.49 ms / 3 676 KiB |
| `service-steady` | 2.89 ms / 4 876 KiB | 2.41 ms / 4 936 KiB | 1.81 ms / 3 418 KiB |

`memory_gc`: heap inicial Core/Full `68 584 B/ctx`, Nano `27 012 B/ctx`. `gc-transient` (`Core`): `5` ciclos, `p50=201.6 µs`, `4.90 MiB` recuperados, `465 741 B` vivos al cierre. `gc-retained` (`Core`): `8` ciclos, `p50=312.5 µs`, `7.22 MiB` recuperados, `1 489 040 B` vivos al cierre, pico `2 088 521 B`. `deltablue` (`Core`): `26` ciclos, `p50=259.3 µs`, `p95=452.7 µs`, `24.01 MiB` recuperados.

### A7 — Test262 por perfil (`tc39/test262 @ 3bdf15a6e251`, `benchmarks/results/a7-test262/`)

- **Nano (`17` directorios base):** `11 884` (`9cbfc31`) → **`12 812` aprobadas**, `3 412` fallidas, `15 038` omitidas, `0` crashes (`+928` neto, `+947` ganadas, `19` falsos positivos retirados). Promovida a `conformance/nano_passlist.txt` (`12 812/12 812`, `0` regresiones).
- **Las `19` pruebas retiradas de la passlist Nano pre-AU (0 regresiones reales):**
  - `18` dependían de que `LOAD_GLOBAL` devolviera `undefined` en `9cbfc31` para globales modernos ausentes en Nano (`Symbol`, `eval`, `Date`, `Proxy`): `built-ins/Array/prototype/at/index-non-numeric-argument-tointeger-invalid.js`, `built-ins/Array/prototype/lastIndexOf/15.4.4.15-2-8.js`, `built-ins/Boolean/prototype/valueOf/S15.6.4.3_A2_T3.js`, `built-ins/Function/15.3.5.4_2-{11,13,57}gs.js`, `built-ins/Object/create/15.2.3.5-4-297.js`, `built-ins/Object/defineProperty/15.2.3.6-4-591.js`, `built-ins/Object/groupBy/invalid-iterable.js`, `built-ins/String/prototype/at/index-non-numeric-argument-tointeger-invalid.js`, `built-ins/String/prototype/replace/tostring-this-throws-symbol.js`, `built-ins/String/prototype/valueOf/non-generic.js`, `language/expressions/function/named-strict-error-reassign-fn-name-in-body-in-eval.js`, `language/expressions/{postfix,prefix}-{decrement,increment}/eval-nostrict.js` (4 pruebas) y `language/statements/class/subclass/builtin-objects/Proxy/no-prototype-throws.js`.
  - `1` (`built-ins/Object/getOwnPropertyNames/15.2.3.4-4-1.js`) pasaba en `9cbfc31` únicamente porque `for..in` no recorría prototipos/arrays antes de `ADR-0065`.
- **Core (`31` directorios ampliados):** `23 048/23 048` sin regresiones en la lista histórica; barrido ampliado **`25 051` aprobadas**, `12 097` fallidas, `1 052` omitidas, `0` crashes (`+2 003` neto sobre `23 048`, `67.4 %` de `37 148` ejecutadas).
- **Full (`31` directorios ampliados):** `23 048/23 048` sin regresiones; barrido ampliado **`25 051` aprobadas**, `12 097` fallidas, `1 052` omitidas, `0` crashes (paridad exacta con Core).

## Consecuencias

- La Entrega 1 cuenta ahora con dos referencias claramente separadas (pre-AU `a1-baseline-9cbfc31/` y post-AU `a3-post-au/`), listas protegidas independientes para Nano (`12 812`) y Core/Full (`23 048` histórica; `25 051` nuevo techo medido) y métricas `RSS`/`PSS`/`Private_Dirty` reales.
- Quedan empíricamente localizados tres focos prioritarios para Entregas 2–4: (1) reserva ansiosa de `256 KiB` de `Tier1State` en contextos Core vacíos (Etapa G2), (2) coste `+6–14 %` de `Full` inactivo respecto a `Core` (Etapa J), y (3) coste `ADR-0059-runtime/IC2` en `deltablue` (`+4.55 %`, Etapa G3).
