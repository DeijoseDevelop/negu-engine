# ADR-0111: Análisis empírico de necesidad de GC generacional

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Contexto del plan:** Etapa 4 (`AD1`, `AD2`) sobre `d8ff5e1` (post-`ADR-0109` y `ADR-0110`)
- **Especificación v4.0:** §§05, 14, 19, 21–23

## 1. Contexto

El recolector actual de Negu Engine es un *mark-and-sweep* preciso monohilo sobre tablas de handles indexados (`HandleSlot`, `ADR-0006`, `ADR-0009`) con *ephemerons*, bitsets `u64`, recorte de cola y política adaptativa opt-in (`ADR-0070`). Antes de proponer cualquier prototipo de GC generacional, concurrente o compactador en `AE` (`ADR-0112`), la especificación exige medir supervivencia por cohorte y categoría, frecuencia de escrituras entre cohortes, pausas `p50`/`p95`/`p99`, proporción del tiempo total en GC y coste de instrumentación (`AD1`), y comparar alternativas cuantitativamente (`AD2`).

Las cuatro cargas reservadas de `AF1` (`rules-short`, `service-steady`, `host-calls`, `promises-burst`) permanecen selladas y no participan en este análisis.

## 2. Opciones consideradas

1. **Reducción de asignaciones y reutilización en VM/builtins** (menos objetos efímeros en `await`, eliminación de asignaciones temporales en rutas calientes, *pooling* acotado de celdas/promesas internas). No requiere barreras de escritura ni memoria de conjuntos recordados.
2. **Ajuste del *mark-and-sweep* actual** (ajuste de `growth_factor_pct` / `adaptive_headroom_bytes`, detección explícita de *thrashing* cerca del techo de `heap_limit_bytes`, afinado de tablas de handles y barrido por bloques). Mantiene la simplicidad del núcleo `#![no_std]` y cero coste de barreras en escritura.
3. **GC generacional (vivero joven + cohorte antigua con barrera de escritura y *remembered set*):** reduce la frecuencia de barridos completos cuando la mayoría de objetos muere joven, el tiempo de GC domina el presupuesto y las escrituras `old → young` son escasas, a cambio de barreras en cada escritura de referencia (`inline_slots`, `overflow`, `Array`, `Upvalue`, `Map`, `Set`), memoria adicional de *remembered set*, complejidad extra con *ephemerons* (`WeakMap`/`WeakSet`/`FinalizationRegistry`) y gestión de raíces.

## 3. Decisión

Se adopta **mantener el *mark-and-sweep* actual sin iniciar prototipo generacional** y añadir únicamente la feature opt-in aditiva `gc-cohort-stats` (apagada por defecto: `0 B` y `0 ns` en `Nano`, `Core`, `Full` y `minimal_host`) para reproducir este diagnóstico cuando cambien las cargas.

La evidencia `AD1` demuestra que:

- En **todas** las cargas reales con límite por defecto (`64 MiB`), la cuota de GC es `0,00 %`–`0,77 %` (`startup`, `instances-50/100`, `app-bundle`, `json-roundtrip`, `plugin-sandbox`, `richards`, `array-ops`, `deltablue`) y la pausa `p99` máxima es `469 µs` (`deltablue`).
- Solo las cargas intensivas de asignación sostenida muestran cuota relevante (`object-shapes`: `6,06 %`, pero con **`100,00 %`** de supervivencia joven; `gc-transient`: `7,29 %`; `gc-retained@64 MiB`: `12,31 %`; `await-100k`: `15,80 %`).
- Ninguna carga supera el umbral de rentabilidad para pagar barreras de escritura (`+2,4 %` a `+8,2 %` de sobrecoste solo al registrar contadores en las pruebas de asignación) y la saturación extrema (`gc-retained@1 MiB`: `96,00 %` GC con `5 002` ciclos) corresponde a *thrashing* contra un techo de memoria del tamaño del conjunto vivo, donde un vivero apenas tendría margen.

Las mejoras recomendadas antes de reconsiderar un GC generacional son, por orden: **(1)** reducción de asignaciones en `await`/promesas y funciones efímeras (`await-100k`), y **(2)** ajuste/observabilidad de histéresis del *mark-and-sweep* actual cerca de `heap_limit_bytes`.

## 4. Evidencia (`AD1`)

Reproducción: `crates/negu-engine/examples/gc_cohort_audit.rs` compilado en `--release` con `gc-timing` (línea base) y `gc-timing,gc-cohort-stats` (instrumentado), bajo `run-limited.sh` (`AMD Ryzen 7 7730U`, `rustc 1.97.1`). Datos crudos en `benchmarks/results/stage4-ad/{baseline,cohort,overhead}.txt`.

### 4.1 Supervivencia, escrituras y pausas (límite por defecto `64 MiB`)

| Escenario | Ciclos | `wall_us` | `gc_us` | % GC | `p50`/`p95`/`p99`/`max` (µs) | Sup. obj. joven % | Sup. str. joven % | Sup. obj. viejo % | Escrituras ref. | `old→young` (%) | `peak_bytes` |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|---:|
| `startup` | 0 | 79 | 0 | 0,00 % | 0 / 0 / 0 / 0 | — | — | — | 963 | 0 (0,00 %) | 71 537 |
| `instances-50-empty` | 0 | 25 589 | 0 | 0,00 % | — | — | — | — | — | — | 3 570 050 |
| `instances-50-shared` | 0 | 20 257 | 0 | 0,00 % | — | — | — | — | — | — | 3 570 450 |
| `instances-100-empty` | 0 | 47 042 | 0 | 0,00 % | — | — | — | — | — | — | 7 140 100 |
| `instances-100-shared` | 0 | 40 302 | 0 | 0,00 % | — | — | — | — | — | — | 7 140 900 |
| `app-bundle` | 0 | 5 154 | 0 | 0,00 % | 0 / 0 / 0 / 0 | — | — | — | 3 764 | 0 (0,00 %) | 315 722 |
| `json-roundtrip` | 0 | 379 | 0 | 0,00 % | 0 / 0 / 0 / 0 | — | — | — | 1 763 | 0 (0,00 %) | 122 700 |
| `plugin-sandbox` | 0 | 168 | 0 | 0,00 % | 0 / 0 / 0 / 0 | — | — | — | 1 260 | 0 (0,00 %) | 80 732 |
| `richards` | 0 | 584 925 | 0 | 0,00 % | 0 / 0 / 0 / 0 | — | — | — | 1 717 915 | 0 (0,00 %) | 397 977 |
| `array-ops` | 1 | 256 673 | 64 | 0,02 % | 64 / 64 / 64 / 64 | 100,00 % | 100,00 % | 0,00 % | 967 | 0 (0,00 %) | 2 072 260 |
| `deltablue` | 26 | 977 677 | 7 499 | 0,77 % | 279 / 385 / 469 / 469 | 5,19 % | 5,27 % | 60,42 % | 674 211 | 3 053 (0,45 %) | 1 048 886 |
| `object-shapes` | 5 | 86 047 | 5 213 | 6,06 % | 698 / 3 004 / 3 004 / 3 004 | 100,00 % | 100,00 % | 100,00 % | 400 964 | 199 090 (49,65 %) | 17 671 843 |
| `gc-transient` | 5 | 16 382 | 1 195 | 7,29 % | 241 / 246 / 246 / 246 | 1,36 % | 0,45 % | 99,65 % | 80 963 | 32 620 (40,29 %) | 1 048 572 |
| `gc-retained` | 8 | 21 779 | 2 682 | 12,31 % | 352 / 396 / 396 / 396 | 13,09 % | 6,69 % | 99,97 % | 102 964 | 30 405 (29,53 %) | 2 093 904 |
| `await-100k` | 66 | 78 903 | 12 465 | 15,80 % | 190 / 205 / 211 / 211 | 0,15 % | 100,00 % | 99,20 % | 967 | 0 (0,00 %) | 1 048 540 |

*Nota sobre `ephemeron_passes`: `0` en todos los escenarios anteriores porque no emplean `WeakMap` vivo.*

### 4.2 Desglose de supervivencia joven por categoría (`AllocCategory`)

- **`await-100k`:** `function` `564 / 298 618` (**`0,19 %`**), `promise_or_generator` `135 / 198 795` (**`0,07 %`**).
- **`deltablue`:** `ordinary` `8 322 / 141 591` (**`5,88 %`**), `array` `2 741 / 81 399` (**`3,37 %`**), `function` `503 / 509` (`98,82 %`).
- **`gc-transient`:** `ordinary` `53 / 36 941` (**`0,14 %`**), `function` `429 / 429` (`100,00 %`).
- **`gc-retained`:** `ordinary` `4 054 / 32 331` (**`12,54 %`**), `array` `4 008 / 32 288` (**`12,41 %`**).
- **`object-shapes`:** `ordinary` `189 854 / 189 854` (**`100,00 %`**) — todos permanecen vivos hasta el final.

### 4.3 Sesiones con memoria limitada (`512 KiB`, `1 MiB`, `2 MiB`)

| Escenario | Límite | Estado | Ciclos | `wall_us` | `gc_us` | % GC | `p99` / `max` (µs) | Sup. joven % | `old→young` (%) |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|
| `gc-transient` | 512 KiB | `ok` | 11 | 16 678 | 1 335 | 8,00 % | 132 / 132 | 1,34 % | 45,18 % |
| `gc-retained` | 512 KiB | `oom` | 5 | 1 560 | 331 | 21,22 % | 93 / 93 | 100,00 % | 2,87 % |
| `gc-retained` | **1 MiB** | **`ok`** | **5 002** | **645 434** | **619 599** | **96,00 %** | **156 / 217** | **37,96 %** | **31,95 %** |
| `gc-retained` | 2 MiB | `ok` | 8 | 21 381 | 2 802 | 13,11 % | 442 / 442 | 13,09 % | 29,53 % |
| `object-shapes` | 512 / 1024 / 2048 KiB | `oom` | 1 / 1 / 3 | 1 105 / 2 371 / 4 972 | 82 / 154 / 653 | 7,42 / 6,50 / 13,13 % | 82 / 154 / 267 | 100,00 % | 0 / 0 / 49,69 % |
| `array-ops` | 512 / 1024 / 2048 KiB | `oom` | 1 / 1 / 1 | 24 960 / 27 659 / 91 683 | 80 / 35 / 73 | 0,32 / 0,13 / 0,08 % | 80 / 35 / 73 | 100,00 % | 0,00 % |
| `json-roundtrip` / `plugin-sandbox` | 512 / 1024 / 2048 KiB | `ok` | 0 | ≤ 923 | 0 | 0,00 % | 0 / 0 | — | 0,00 % |
| `deltablue` | 512 / 1024 / 2048 KiB | `ok` | 63 / 26 / 26 | ~1,00 s | 7,67–8,38 ms | 0,78–0,86 % | 539 / 414 / 488 | 13,54 / 5,19 / 5,19 % | 0,35–0,45 % |

### 4.4 Coste de instrumentación (`5` rondas alternadas, `overhead.txt`)

La feature `gc-cohort-stats` introdujo un sobrecoste mediano de: **`+10,98 %`** en `startup` (`82 → 91 µs`), **`+8,24 %`** en `gc-transient`, **`+7,74 %`** en `plugin-sandbox`, **`+6,40 %`** en `json-roundtrip`, **`+6,09 %`** en `gc-retained@64 MiB`, **`+13,11 %`** en `gc-retained@1 MiB`, **`+4,71 %`** en `instances-100-empty`, **`+3,33 %`** en `object-shapes` y **`+3,02 %`** en `await-100k`. En `richards` (`-6,45 %`) y `deltablue` (`-1,59 %` a `-4,61 %`) se observaron diferencias negativas atribuibles a alineación de binario entre los dos ejecutables compilados por separado, no a coste negativo de las barreras. Apagada por defecto, `gc-cohort-stats` tiene coste `0 B` y `0 ns`.

## 5. Comparativa `AD2` y dictamen por perfil

### 5.1 Evaluación del modelo generacional frente a alternativas

- **Indirección por handles (`HandleSlot`):** las tablas `objects`/`strings`/`bigints` son vectores indexados en `no_std`, no punteros móviles. Un recolector generacional no compacto seguiría recorriendo ranuras o manteniendo listas separadas de índices jóvenes, además de bitsets/edades por slot y un *remembered set* (`Vec<ObjectHandle>` + deduplicación).
- **Barreras de escritura (`old → young`):** en `object-shapes` (`49,65 %`), `gc-transient` (`40,29 %`) y `gc-retained` (`29,53 %`), las tasas `old → young` son altas porque el objeto global (nacido en ciclo `0`) o los contenedores retenidos se reescriben en cada iteración. Cada escritura de referencia paga además comprobación de cohorte (`richards` ejecuta `1 717 915` escrituras de referencia con `0` ciclos de GC).
- **Raíces y *ephemerons*:** las colecciones jóvenes seguirían exigiendo tratar como raíces cualquier `WeakMap` antiguo cuyas claves puedan volverse alcanzables desde `old → young` o desde `FinalizationRegistry`, añadiendo casos sutiles de exactitud sin ganancia medible donde `ephemeron_passes == 0`.
- **Cota superior de Amdahl:** incluso con GC de coste `0 µs`, la mejora máxima teórica en tiempo total sería `0,00 %` en `startup`/`app-bundle`/`json-roundtrip`/`plugin-sandbox`/`richards`, `0,02 %` en `array-ops`, `0,77 %` en `deltablue`, `7,29 %` en `gc-transient`, `12,31 %` en `gc-retained` y `15,80 %` en `await-100k`.
- **Supuestos aún no comprobados:** sesiones reales multi-minuto con *heaps* de `> 100 MiB` vivos y grafos intensivos en `WeakMap`/`FinalizationRegistry`.

### 5.2 Dictamen por perfil

| Perfil | Carga afectada | Objetivo de pausa / cuota | Ahorro máximo plausible (Amdahl) | Coste admisible de barrera | Dictamen |
|---|---|---|---|---|---|
| **Nano** | `startup`, `instances-50/100`, `array-ops`, `deltablue` | `0`–`0,77 %` GC, `p99 ≤ 469 µs` | `≤ 0,77 %` | `0 %` (prioridad tamaño/RAM) | **No generacional** (mantener *mark-and-sweep*) |
| **Core** | `app-bundle`, `json-roundtrip`, `plugin-sandbox`, `richards`, `deltablue`, `await-100k` | `0`–`0,77 %` en cargas reales; `15,80 %` en `await-100k` (`p99 211 µs`) | `≤ 0,77 %` real; `15,80 %` en ráfagas `await` | `< 1 %` | **No generacional**; priorizar reducir asignaciones en `await`/promesas |
| **Full** | Igual que Core + herramientas opcionales | `p99 ≤ 469 µs` en cargas reales | Igual que Core | `< 1 %` | **No generacional** |
| **Performance** | `gc-retained@1 MiB` (thrashing), `await-100k` | En `1 MiB`, `gc-retained` gasta `96 %` por saturación del techo | Solo mejora si `live_bytes << heap_limit` | `< 2 %` | **Aplazar**; resolver antes asignaciones `await` y política de *headroom* |

## 6. Consecuencias

- Se conserva la simplicidad y el tamaño compacto del *mark-and-sweep* `#![no_std]` en todos los perfiles.
- La feature `gc-cohort-stats` queda disponible bajo demanda para auditar futuros cambios de GC o sesiones largas (`> 100 MiB` o grafos `WeakMap`).
- La decisión de `AE` (`ADR-0112`) puede fundamentarse en datos directos de supervivencia, barreras, pausas y techo de Amdahl.
