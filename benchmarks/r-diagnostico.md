# Diagnóstico del motor compartido (R1–R6) y línea base AC1/AC2/AC5/AC6

| Campo | Contenido |
|---|---|
| **Identidad** | Tareas **R1–R6**, **AC1**, **AC2**, control inicial **AC5** (19 bibliotecas) y base **AC6** (`json-roundtrip`, `plugin-sandbox`). Base de código: `1b7803e770a8dd80b6177818c1710d81f7c6f3ea` más cambios locales de **R2** ([ADR-0097](../docs/adr/0097-ensayos-emparejados-negu-lab.md), estado `propuesto`), `--write-status-tsv` en `negu-test262`, extensiones R3 en `phase_bench.rs` y ejemplo R4 `vm_work_profile.rs`. Los dos planes maestros, `README.md` y `docs/README.md` permanecen sin commitear por indicación del usuario. |
| **Pregunta** | Renovar las referencias emparejadas de Nano/Core/Full, proteger Test262 y la estabilidad de pila de 1 MiB, y explicar qué parte del tiempo de `closures`, `arithmetic-loop`, `fibonacci`, `richards`, `deltablue`, `array-ops`, `object-shapes` y `startup` se puede recuperar en cada perfil para fijar el orden empírico de S–Z. |
| **Reproducción** | GNU/Linux x86-64, AMD Ryzen 7 7730U (8 núcleos / 16 hilos), `rustc 1.97.1 (8bab26f4f 2026-07-14)` (`1.100.1` adicional en AC2). Restricción del entorno: sin bus `systemd-run --user` (`XDG_RUNTIME_DIR` no definido); se aplicó el equivalente en espacio de usuario (`flock`, RAM disponible ≥ 4 GiB y ≥ 20 %, dos ventanas de 3 s con CPU global ≤ 70 %, `CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 RAYON_NUM_THREADS=1 MAKEFLAGS=-j1 NEGU_LAB_JOBS=1 nice -n 15`). Contadores hardware PMU inaccesibles (`/proc/sys/kernel/perf_event_paranoid = 4`). Manifiesto y hashes SHA-256 en `benchmarks/results/r1-baseline/manifest.json`. Semilla emparejada R1: `0x4e45475552310001`. |
| **Resultado** | 160 series `measure` (0 fallos/omisiones) + 6 campañas emparejadas AB/BA (`2 220` pares = `4 440` procesos, **0 inválidos, 0 errores de salida**). Nano vs MicroQuickJS (`bc`): **1/10** (`string-build` `0,024×`); Core T1 vs QuickJS-ng (`bc`): **0/10** (`1,170×–3,757×`); Core T1 vs Boa (`src`): **10/10** (`0,055×–0,558×`); Full T1 vs Hermes (`bc`): **2/10** confirmadas (`startup` `0,560×`, `array-ops` `0,889×`, `app-bundle` inconclusa `0,922×`). Full T1 resultó **5 %–14,5 % más rápido que Core T1** en 6/10 cargas en el control interno. Detalles en las tablas siguientes. |
| **Corrección** | **AC1**: 0 pérdidas y 0 cierres inesperados en Nano (`13 358/16 224`), Core (`27 952/37 148`) y Full (`27 952/37 148`, idéntico a Core); `AggregateError` `21/25`, `module-code` `114/334` (`267` omitidas). **AC2**: `audit_au3` (17/17) y `embedder_safety` (4/4) pasaron en debug y release con Rust `1.97.1` y `1.100.1` en pila de 1 MiB. **AC5**: `19/19` en UTC (T0/T1) y `18/19` en local (`dayjs`). **AC6 base**: `json-roundtrip` y `plugin-sandbox` verificados con salidas idénticas (20 series, 0 fallos). Cargas reservadas de AF1 (`rules-short`, `service-steady`, `host-calls`, `promises-burst`): **selladas sin ejecutar**. |
| **Decisión** | Cerrar la fase diagnóstica R1–R6 e iniciar intervenciones en el orden empírico **V → S → T → U → X → AA → W → Y → Z**, empezando por accesos globales/propiedades (**V**), seguido de despacho y estabilidad de codegen (**S**) y marcos de llamada (**T**). No priorizar GC generacional todavía (GC es `0,45 %` en `deltablue` y `0 %` en `closures`/`arithmetic-loop`/`fibonacci`/`richards`). |

---

## 1. R1 — Línea base emparejada (30 pares; 100 en `startup`)

Todos los ensayos usaron `negu-lab paired --suite base --pairs 30 --startup-pairs 100 --seed 0x4e45475552310001 --warmup 1 --bootstrap 10000` (bonferroni `M=10`, IC simultáneo `99,5 %`, margen práctico `5 %`, umbral de regresión `3 %`). **0 pares inválidos y 0 discrepancias de salida en las 60 comparaciones.**

### 1.1 Nano T0 ↔ MicroQuickJS (bytecode)

Directorio: `benchmarks/results/20261229T154516Z_paired_r1-nano-mquickjs-bc`.

| Carga | Vál/Inv | mquickjs med. | Nano T0 med. | Ratio | IC 95 % | IC 99,5 % | RSS mquickjs / Nano | Veredicto | Delta vs `60fe2d4` |
|---|---:|---:|---:|---:|---|---|---:|---|---:|
| `startup` | 100/0 | 0,762 ms | 1,305 ms | 1,712× | [1,653, 1,780] | [1,627, 1,822] | 2 002 / 2 938 KiB | `confirmed_regression` | −0,030 |
| `fibonacci` | 30/0 | 26,007 ms | 97,432 ms | 3,746× | [3,679, 3,837] | [3,658, 3,887] | 1 928 / 2 932 KiB | `confirmed_regression` | −0,970 |
| `arithmetic-loop` | 30/0 | 262,311 ms | 2 064,872 ms | 7,872× | [7,710, 8,040] | [7,657, 8,261] | 1 974 / 2 934 KiB | `confirmed_regression` | −1,394 |
| `string-build` | 30/0 | 1 312,473 ms | 31,685 ms | **0,024×** | [0,023, 0,024] | [0,022, 0,025] | 67 390 / 6 722 KiB | `confirmed_simultaneous` | −0,002 |
| `array-ops` | 30/0 | 396,609 ms | 766,767 ms | 1,933× | [1,909, 1,947] | [1,899, 1,957] | 26 084 / 16 624 KiB | `confirmed_regression` | +0,076 |
| `object-shapes` | 30/0 | 53,489 ms | 234,934 ms | 4,392× | [4,212, 4,450] | [4,142, 4,490] | 33 278 / 20 928 KiB | `confirmed_regression` | +0,751 |
| `closures` | 30/0 | 23,709 ms | 202,825 ms | 8,555× | [8,408, 8,794] | [8,269, 8,954] | 2 128 / 3 416 KiB | `confirmed_regression` | −3,036 |
| `app-bundle` | 30/0 | 1,317 ms | 3,216 ms | 2,442× | [2,285, 2,524] | [2,188, 2,565] | 2 184 / 3 524 KiB | `confirmed_regression` | +0,008 |
| `richards` | 30/0 | 252,910 ms | 1 239,127 ms | 4,899× | [4,866, 4,921] | [4,847, 4,935] | 2 904 / 3 308 KiB | `confirmed_regression` | +0,300 |
| `deltablue` | 30/0 | 483,216 ms | 1 709,918 ms | 3,539× | [3,501, 3,577] | [3,485, 3,603] | 52 220 / 4 416 KiB | `confirmed_regression` | −0,066 |

Confirmadas simultáneas más rápidas: **1/10**. Menor RSS mediano: **4/10** (`string-build`, `array-ops`, `object-shapes`, `deltablue`).

### 1.2 Core T1 ↔ QuickJS-ng (bytecode y fuente)

Bytecode: `benchmarks/results/20261229T155006Z_paired_r1-core-qjs-bc`. Fuente: `benchmarks/results/20261229T155326Z_paired_r1-core-qjs-src`.

| Carga | qjs-bc med. | Core-bc med. | Ratio bc | IC 99,5 % bc | Ratio src | IC 99,5 % src | RSS qjs / Core (bc) | Veredicto bc | Delta bc vs `60fe2d4` |
|---|---:|---:|---:|---|---:|---|---:|---|---:|
| `startup` | 1,213 ms | 2,220 ms | 1,830× | [1,766, 1,890] | 1,632× | [1,533, 1,743] | 3 256 / 4 618 KiB | `confirmed_regression` | +0,003 |
| `fibonacci` | 32,368 ms | 93,301 ms | 2,882× | [2,823, 2,947] | 2,851× | [2,788, 2,903] | 3 252 / 4 598 KiB | `confirmed_regression` | −0,969 |
| `arithmetic-loop` | 236,748 ms | 889,546 ms | 3,757× | [3,678, 3,856] | 3,776× | [3,664, 3,846] | 3 266 / 4 608 KiB | `confirmed_regression` | −0,383 |
| `string-build` | 8,734 ms | 17,787 ms | 2,037× | [1,933, 2,159] | 2,076× | [2,001, 2,172] | 3 740 / 8 410 KiB | `confirmed_regression` | −0,104 |
| `array-ops` | 321,557 ms | 606,660 ms | 1,887× | [1,858, 1,906] | 1,895× | [1,858, 1,926] | 26 664 / 18 364 KiB | `confirmed_regression` | −0,046 |
| `object-shapes` | 107,999 ms | 126,391 ms | 1,170× | [1,136, 1,193] | 1,148× | [1,111, 1,182] | 33 246 / 22 632 KiB | `confirmed_regression` | −0,210 |
| `closures` | 30,404 ms | 104,113 ms | 3,424× | [3,356, 3,479] | 3,341× | [3,270, 3,431] | 3 502 / 5 086 KiB | `confirmed_regression` | −1,032 |
| `app-bundle` | 2,103 ms | 4,116 ms | 1,957× | [1,768, 2,111] | 1,304× | [1,225, 1,385] | 3 642 / 5 302 KiB | `confirmed_regression` | +0,289 |
| `richards` | 439,846 ms | 998,816 ms | 2,271× | [2,212, 2,303] | 2,247× | [2,214, 2,305] | 3 296 / 4 986 KiB | `confirmed_regression` | +0,147 |
| `deltablue` | 822,698 ms | 1 475,084 ms | 1,793× | [1,773, 1,815] | 1,779× | [1,757, 1,807] | 3 570 / 6 088 KiB | `confirmed_regression` | −0,016 |

Confirmadas simultáneas más rápidas: **0/10** (bc y src). Menor RSS mediano: **2/10** (`array-ops`, `object-shapes`).

Referencia secundaria **Core T1 vs Boa (fuente)** (`negu-lab measure`, 10 corridas; `core-t1`: `20261229T153319Z`, `boa`: `20261229T153543Z`): **10/10** menores medianas en Negu (`0,055×` en `string-build`, `0,112×` en `arithmetic-loop`, `0,179×` en `closures`, `0,224×` en `object-shapes`, `0,395×` en `array-ops`, `0,404×` en `deltablue`, `0,465×` en `startup`, `0,473×` en `app-bundle`, `0,497×` en `fibonacci`, `0,558×` en `richards`).

### 1.3 Full T1 ↔ Static Hermes (bytecode y fuente)

Bytecode: `benchmarks/results/20261229T155647Z_paired_r1-full-hermes-bc`. Fuente: `benchmarks/results/20261229T155947Z_paired_r1-full-hermes-src`.

| Carga | Hermes-bc med. | Full-bc med. | Ratio bc | IC 99,5 % bc | Ratio src | IC 99,5 % src | RSS Hermes / Full (bc) | Veredicto bc | Delta bc vs `60fe2d4` |
|---|---:|---:|---:|---|---:|---|---:|---|---:|
| `startup` | 3,994 ms | 2,237 ms | **0,560×** | [0,511, 0,611] | **0,509×** | [0,468, 0,551] | 9 526 / 4 814 KiB | `confirmed_simultaneous` | −0,079 |
| `fibonacci` | 25,018 ms | 88,411 ms | 3,534× | [3,377, 3,660] | 3,339× | [3,266, 3,491] | 9 538 / 4 824 KiB | `confirmed_regression` | −1,285 |
| `arithmetic-loop` | 377,592 ms | 826,758 ms | 2,190× | [2,166, 2,254] | 2,180× | [2,155, 2,199] | 9 536 / 4 806 KiB | `confirmed_regression` | +0,034 |
| `string-build` | 9,851 ms | 17,339 ms | 1,760× | [1,655, 1,842] | 1,631× | [1,567, 1,705] | 12 168 / 8 560 KiB | `confirmed_regression` | −0,200 |
| `array-ops` | 674,634 ms | 599,653 ms | **0,889×** | [0,873, 0,904] | **0,885×** | [0,873, 0,896] | 18 504 / 18 526 KiB | `confirmed_simultaneous` | −0,012 |
| `object-shapes` | 46,624 ms | 115,229 ms | 2,471× | [2,408, 2,544] | 2,419× | [2,367, 2,473] | 32 192 / 22 908 KiB | `confirmed_regression` | +0,298 |
| `closures` | 31,317 ms | 99,197 ms | 3,167× | [3,126, 3,252] | 3,087× | [3,045, 3,156] | 9 654 / 5 254 KiB | `confirmed_regression` | −0,881 |
| `app-bundle` | 4,297 ms | 3,960 ms | 0,922× | [0,778, 1,016] | **0,293×** | [0,278, 0,304] | 9 478 / 5 466 KiB | `inconclusive` | +0,060 |
| `richards` | 178,707 ms | 841,121 ms | 4,707× | [4,635, 4,754] | 4,564× | [4,474, 4,735] | 9 800 / 5 186 KiB | `confirmed_regression` | −0,201 |
| `deltablue` | 355,336 ms | 1 366,655 ms | 3,846× | [3,781, 3,901] | 3,739× | [3,695, 3,789] | 13 952 / 6 312 KiB | `confirmed_regression` | +0,053 |

Confirmadas simultáneas más rápidas: **2/10** en bytecode (`3/10` en fuente). Menor RSS mediano: **9/10** en bytecode (`array-ops`: 18 526 vs 18 504 KiB).

### 1.4 Control interno: Full T1 ↔ Core T1 (bytecode idéntico)

Directorio: `benchmarks/results/20261229T160249Z_paired_r1-core-vs-full-bc`.

Sorpresa significativa: con herramientas apagadas y los mismos bytes `.nbc`, **Full T1 fue entre 5,3 % y 14,5 % más rápido que Core T1** en 6/10 cargas (`richards` `0,855×`, `object-shapes` `0,917×`, `deltablue` `0,918×`, `arithmetic-loop` `0,929×`, `fibonacci` `0,939×`, `closures` `0,947×`; inconclusas en `startup` `0,984×`, `app-bundle` `0,980×`, `array-ops` `0,984×`, `string-build` `0,968×`). El RSS de Full es ~170–260 KiB mayor (`4 802` vs `4 596 KiB` en `arithmetic-loop`). Esta diferencia sistemática sobre el mismo código fuente VM evidencia **sensibilidad de `dispatch_until` al layout/inlining de LLVM** cuando se habilita la feature `debug`, lo que justifica directamente inspeccionar el código generado en **S1**.

### 1.5 Tamaños separados

| Artefacto | Perfil Cargo | Bytes | `text` / `data` / `bss` |
|---|---|---:|---|
| `negu` (Core CLI) | `release` | 3 250 136 B | 2 738 219 / 64 136 / 1 314 |
| `negu` (Full CLI) | `release` | 3 374 424 B | 2 842 987 / 64 512 / 2 650 |
| `examples/nano` | `release` | 1 278 776 B | 1 022 921 / 24 720 / 2 938 |
| `minimal_host` Nano | `release-size` | 748 704 B | — |
| `minimal_host` Nano `fixed-handles` | `release-size` | 748 560 B | — |
| `minimal_host` `runtime-only` | `release-size` | 1 202 824 B | — |
| `minimal_host` Core | `release-size` | 1 624 208 B | — (+26 112 B con `intl`; +38 072 B con `aot-hooks`) |
| `minimal_host` Full | `release-size` | 1 626 336 B | — (+26 080 B con `intl`) |
| `negu` Core CLI / Full CLI / `nano` | `release-size` | 1 774 776 / 1 831 344 / 748 688 B | — |
| `libnegu.so` / `libnegu.a` | `release-size` | 1 874 416 / 33 110 192 B | — |
| Referencias (`mquickjs` / `qjs` / `qjs-bcrun` / `hermes` / `boa` / `xst`) | vendor | 396 560 / 1 490 928 / 1 452 896 / 7 760 600 / 33 770 456 / 2 298 896 B | — |

---

## 2. Protecciones AC1, AC2, AC5 y AC6 base

- **AC1 (`benchmarks/results/ac1-baseline/`)**:
  - Nano (17 dir.): `13 358` aprobadas / `16 224` ejecutadas (82,33 %), `2 866` fallidas, `15 038` omitidas, `0` cierres, **0 perdidas, 0 ganadas**.
  - Core (31 dir.): `27 952` aprobadas / `37 148` ejecutadas (75,24 %), `9 196` fallidas, `1 052` omitidas, `0` cierres, **0 perdidas, 0 ganadas**. Omisiones: `957` `dynamic-import`, `42` `import-attributes`, `35` `tail-call-optimization`, `18` `top-level-await`.
  - Full (31 dir.): `27 952` aprobadas / `37 148` ejecutadas (75,24 %), **0 diferencias** respecto a Core.
  - Conjuntos adicionales (Core y Full): `built-ins/AggregateError` `21/25`; `language/module-code` `114/334` (`267` omitidas: `251` `top-level-await`, `14` `import-attributes`, `2` `dynamic-import`).
  - Intersección Nano vs Core: `13 353` comunes, `5` solo Nano (`reviver-*` y `language/types/reference/8.7.2-1-s.js`), `14 599` solo Core.
- **AC2 (pila de 1 MiB)**: `audit_au3` (`17/17`, incluidos 10 000 ternarios/flechas directos y en `eval`, y 55 funciones anidadas en release) y `embedder_safety` (`4/4`) pasaron en debug y release con Rust `1.97.1` y Rust `1.100.1`.
- **AC5 inicial (19 bibliotecas vs QuickJS-ng v0.19.0)**: UTC T0 `19/19`, UTC T1 `19/19`, local T1 `18/19` (`dayjs`).
- **AC6 base (`benchmarks/results/r1-baseline/ac6_dirs.tsv`, sin tocar las 4 cargas selladas de AF1)**:
  - `json-roundtrip` (`bc`): Core T0 `2,64 ms`, Core T1 `2,73 ms`, QuickJS-ng `1,48 ms`, Full T1 `3,08 ms`, Hermes `3,78 ms`.
  - `plugin-sandbox` (`bc`): Core T0 `2,46 ms`, Core T1 `2,24 ms`, QuickJS-ng `1,27 ms`, Full T1 `2,44 ms`, Hermes `5,34 ms`.
  - 20 series, **0 fallos, 0 discrepancias**.

---

## 3. R3 — Fases del ciclo de vida y sobrecarga del observador

Datos en `benchmarks/results/r3-phases/*.jsonl` (5 corridas por carga). Tiempo de CPU medido vía `/proc/self/schedstat` campo 1 (`schedstat_ns`): en todas las cargas de cómputo `cpu_ns ≈ wall_ns` (>99 % ligadas a CPU). `poll_jobs_ns` fue `0,0–1,4 µs` en las 10 cargas base. `encode_ns` permanece `null` porque `negu_compiler::compile_with_metrics` agrupa generación y codificación en `codegen_ns`. Contadores hardware PMU inaccesibles (`perf_event_paranoid = 4`).

| Carga | Perfil | Compile (p / h / c) | Verify | Install | Run (med.) | Same-inst. | Destroy |
|---|---|---:|---:|---:|---:|---:|---:|
| `startup` | Nano T0 / Core T1 | 78,7 µs / 74,8 µs | 1,7 / 1,5 µs | 322,1 / 575,3 µs | 0,005 / 0,034 ms | 0,001 / 0,001 ms | 29,8 / 58,0 µs |
| `app-bundle` | Nano T0 / Core T1 | 6,55 / 6,34 ms (p 2,9 / h 0,5 / c 2,0) | 341,6 / 320,6 µs | 178,9 / 543,4 µs | 0,634 / 0,559 ms | 0,555 / 0,510 ms | 71,3 / 101,3 µs |
| `arithmetic-loop` | Nano T0 / Core T0 / Core T1 | ~95–108 µs | ~2,2 µs | 241,7 / 616,1 / 691,9 µs | 2 002 / 3 844 / 841 ms | 2 115 / 3 983 / 849 ms | 75 / 157 / 198 µs |
| `closures` | Nano T0 / Core T1 | 149 / 169 µs | 4,4 µs | 207 / 643 µs | 212 / 99 ms | 225 / 99 ms | 110 / 192 µs |
| `fibonacci` | Nano T0 / Core T1 | 100 / 118 µs | 2,4 / 3,1 µs | 259 / 657 µs | 98,5 / 86,4 ms | 96,8 / 89,3 ms | 68 / 156 µs |
| `richards` | Nano T0 / Core T1 | 858 / 833 µs | 44,1 / 36,6 µs | 210 / 625 µs | 1 194 / 904 ms | 1 232 / 933 ms | 145 / 274 µs |
| `deltablue` | Nano T0 / Core T1 | 1 329 / 1 343 µs | 72,3 µs | 212 / 617 µs | 1 720 / 1 389 ms | `same_ok=False` | 305 / 350 µs |

**Sobrecarga del observador (`--profile-json`, muestreo cada 256 insns)**: `fibonacci` `1,214×`, `closures` `1,335×`, `deltablue` `1,381×`, `arithmetic-loop` `1,466×`, `richards` `1,491×`.

---

## 4. R4 — Trabajo de la VM, cachés T1, asignaciones y GC

Datos en `benchmarks/results/r4-vm-work/*.json`. En `vm_work_profile`, `instructions_executed` marcó `0` porque `poll_jobs` sobrescribe `ctx.last_budget_left`; el volumen dinámico se estima con `total_samples * 256`.

| Carga (Core T1) | Est. insns | T1 `get` (hit/miss) | T1 `set` (hit/miss) | `proto_hits` | `mega` | `icB` | Alloc (cnt / KiB) | GC (ciclos / pausa) | Pares calientes dominantes |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `arithmetic-loop` | 160,0 M | 40,0 M / 12 | 20,0 M / 8 | 0 | 0 | 3 072 | 1 197 / 69,5 | 0 / 0 µs | *(nota: 256 es múltiplo del periodo 16 del bucle)* |
| `closures` | 13,5 M | 3,01 M / 32 | 1,00 M / 20 | 999 | 0 | 3 072 | 6 205 / 460,5 | 0 / 0 µs | `LOAD_GLOBAL->STA`, `STA->LOAD_GLOBAL`, `STA->CALL_METHOD` |
| `fibonacci` | 11,8 M | 1,03 M / 8 | 0 / 2 | 0 | 0 | 3 072 | 1 199 / 69,7 | 0 / 0 µs | `STA->LDA`, `LDA->CALL`, `SUB_I8->STA`, `LDA->SUB_I8` |
| `array-ops` | 48,9 M | 5,50 M / 38 | 1,50 M / 14 | 500 k | 0 | 3 072 | 1 214 / 70,2 | 1 / 68 µs | **`RET->LD_UNDEF` (63,2 % de muestras)**, `LOAD_GLOBAL->STA` |
| `object-shapes` | 12,0 M | 3,80 M / 44 | 1,40 M / 22 | 200 k | 0 | 3 072 | 201 206 / 15 695 | 5 / 5 139 µs | `STA->LOAD_GLOBAL`, `ADD->STA`, `LOAD_GLOBAL->GET_PROP` |
| `string-build` | 1,35 M | 312 k / 24 | 204 k / 16 | 0 | 0 | 3 072 | 101 205 / 4 757 (`rope` 99 985) | 3 / 760 µs | `LOAD_GLOBAL->STA`, `STA->LDK`, `ADD->STORE_GLOBAL` |
| `richards` | 119,3 M | **23,0 M / 2,65 M (10,3 %)** | **4,46 M / 1,22 M (21,5 %)** | 3,85 M | **0** | 49 224 | 6 580 / 359,4 | 0 / 0 µs | `GET_PROP->STA`, `LD_THIS->GET_PROP`, `STA->LDA` |
| `deltablue` | 172,2 M | **34,2 M / 2,10 M (5,8 %)** | **1,99 M / 0,49 M (19,8 %)** | 10,84 M | **0** | 100 272 | 401 040 / 22 999 | 26 / 6 595 µs | `STA->LDA`, `GET_PROP->STA`, `LD_THIS->GET_PROP`, `STA->CALL_METHOD` |

**Hallazgo clave de R4**:
- En `richards` y `deltablue` hay **6,46 millones de fallos de IC** con `megamorphic_sites = 0` (`richards`: 2,65 M `get_misses` + 1,22 M `set_misses`; `deltablue`: 2,10 M `get_misses` + 0,49 M `set_misses`). Es un blanco prioritario de **V/AA**.
- En `array-ops`, el **63,2 %** de las muestras cae en `RET -> LD_UNDEF`, apuntando al bucle de comparación JS dentro de `Array.prototype.sort`.
- El GC representa únicamente **0 %** en `closures`/`arithmetic-loop`/`fibonacci`/`richards`, **0,45 %** en `deltablue` (`6,6 ms` / `1 475 ms`) y **4,1 %** en `object-shapes` (`5,1 ms` / `126 ms`).
- **Advertencia metodológica**: en `arithmetic-loop`, `sample_interval = 256` entró en fase con el periodo exacto de 16 instrucciones del bucle (`LOAD_GLOBAL -> MUL_I8` en el 100 % de muestras). En campañas R4 futuras conviene usar un intervalo primo (p. ej. `257`).
- **Coste con contadores activos** (`vm_work_profile` instrumentado vs `--no-counters`): `1,12×–1,55×` (`array-ops` `1,12×`, `deltablue` `1,33×`, `closures` `1,33×`, `object-shapes` `1,43×`, `richards` `1,47×`, `arithmetic-loop` `1,48×`, `string-build` `1,54×`).

---

## 5. R5 — Contraste controlado de hipótesis

Datos en `benchmarks/results/r5-hypotheses/r5.json` (`7` corridas + `1` warmup vía `rss-run`, **todas las salidas consistentes** entre motores).

| Experimento | Nano T0 | Core T0 | Core T1 | Full T1 | QuickJS-ng | mquickjs | Conclusión |
|---|---:|---:|---:|---:|---:|---:|---|
| `closures_full` | 205,19 ms | 205,82 ms | 106,84 ms | 98,86 ms | 30,84 ms | 24,18 ms | Línea base |
| `closures_create_only` | 2,58 ms | 3,67 ms | 3,07 ms | 3,03 ms | 1,99 ms | 1,06 ms | Crear 1 000 cierres = solo **1,3–2,9 %** |
| `closures_local_loop` | **90,13 ms** | 112,87 ms | **85,30 ms** | 81,08 ms | 27,18 ms | 25,20 ms | Globales del bucle cuestan **115 ms (Nano) / 21,5 ms (Core T1)** |
| `closures_direct_call_capture` | 52,26 ms | 59,20 ms | 60,76 ms | 58,22 ms | 21,28 ms | 20,41 ms | `counters[c]` cuesta **38 ms (Nano) / 24,5 ms (Core T1)** |
| `closures_direct_readonly_capture` | 49,93 ms | 57,50 ms | 57,25 ms | 55,17 ms | 24,64 ms | 17,50 ms | Escritura en celda solo **2,3–3,5 ms** |
| `closures_direct_no_capture` | **46,38 ms** | 55,16 ms | **56,06 ms** | 51,41 ms | 21,57 ms | 16,67 ms | Captura total = **~5–6 ms**; la llamada ordinaria cuesta **92–112 ns/call** (~3× ref.) |
| `arith_global` | 2 012,31 ms | 3 972,23 ms | 903,44 ms | 825,87 ms | 240,18 ms | 264,53 ms | Línea base (10 M iteraciones) |
| `arith_local` | **438,42 ms** | **563,15 ms** | **566,44 ms** | **513,23 ms** | 172,45 ms | 242,49 ms | Globales = **78,2 % (Nano) / 85,8 % (Core T0) / 37,3 % (Core T1)** |
| `arith_captured` | 567,36 ms | 718,85 ms | 733,75 ms | 681,20 ms | 252,63 ms | 265,10 ms | Celda capturada añade 129–167 ms sobre local |
| `fib_recursive` | 100,36 ms | 122,53 ms | 94,18 ms | 90,16 ms | 34,35 ms | 28,25 ms | ~1,03 M llamadas = **91–97 ns/call** (~3× ref.) |
| `fib_direct_calls` | 116,17 ms | 149,22 ms | 124,56 ms | 111,88 ms | 42,15 ms | 42,19 ms | Confirma coste de marco/retorno (121 vs 41 ns/call) |
| `fib_iterative` | 1,42 ms | 2,16 ms | 2,11 ms | 2,18 ms | 1,23 ms | 0,80 ms | = piso de proceso |
| `ctrl_startup_empty` / `expr` | 1,44 / 1,38 ms | 2,25 / 2,19 ms | 2,10 / 2,18 ms | 2,21 / 2,40 ms | 1,30 / 1,32 ms | 0,83 / 0,88 ms | ~100 % piso de proceso + bootstrap |
| `ctrl_obj_mono_1` | 16,25 ms | 21,42 ms | 17,43 ms | 15,99 ms | 6,66 ms | 5,72 ms | 200 k accesos |
| `ctrl_obj_poly_2` | 25,82 ms | 36,56 ms | 23,01 ms | 21,32 ms | 9,06 ms | 7,11 ms | +32 % sobre monomórfico en Core T1 |
| `ctrl_obj_poly_4` / `mega_8` | 21,32 / 20,93 ms | 29,74 / 28,83 ms | 16,97 / 21,41 ms | 15,90 / 18,95 ms | 6,12 / 6,69 ms | 5,72 / 5,77 ms | +26 % al cruzar a 8 formas |
| `ctrl_obj_dict` / `proto3` | 12,78 / 14,21 ms | 15,75 / 18,38 ms | 12,88 / 13,46 ms | 11,98 / 11,75 ms | 4,61 / 6,31 ms | 5,05 / 5,13 ms | Estable con IC en T1 |

*(Nota: `insns=0` en `r5_hypotheses.py` se debe al mismo efecto de `poll_jobs` reseteando `last_budget_left` en `negu --profile-json`.)*

---

## 6. R6 — Los tres costes principales por perfil y orden efectivo de S–Z

### Nano T0 (vs MicroQuickJS)
1. **Accesos globales sin caché (`LOAD_GLOBAL`/`STORE_GLOBAL`, V)**: **1 574 ms (78,2 %)** de `arithmetic-loop` (`2 012 → 438 ms`) y **115 ms (56,1 %)** de `closures` (`205 → 90 ms`). *Falsación*: si el cuello fuese la aritmética, pasar `i` y `acc` a locales no reduciría 4,6× el tiempo.
2. **Despacho y bucle aritmético local (`dispatch_until`, S/U)**: en `arith_local` todavía tarda **438 ms** (vs `242 ms` en mquickjs, `1,81×`). *Falsación*: sin globales ni llamadas ni asignaciones queda un exceso de ~196 ms.
3. **Llamadas/marcos/retornos + acceso a array (T/X)**: `closures_direct_no_capture` **46,4 ms** (`92 ns/call` vs `33 ns/call`), `counters[c]` **37,9 ms**, `fib_recursive` **100,4 ms** (`97 ns/call` vs `27 ns/call`), y creación de contexto `200–322 µs` en `startup` (W).
- *Fracción aún sin explicar*: la diferencia exacta entre `GET_PROP`/`SET_PROP` y despacho en `richards` (`1 239 ms`) y `deltablue` (`1 710 ms`), que se aislará al completar V y S.

### Core T1 (vs QuickJS-ng)
1. **Globales y fallos de IC en propiedades (V/AA)**: en `arithmetic-loop`, incluso con `100 %` de aciertos de IC, los globales cuestan **337 ms (37,3 %)** (`903 → 566 ms`). En `richards` (`999 ms`) y `deltablue` (`1 475 ms`) hay **3,87 M** y **2,60 M** de fallos de IC con `mega = 0`! *Falsación*: `arith_local` eliminó 337 ms sin tocar el resto del cuerpo.
2. **Despacho + layout LLVM de `dispatch_until` (S/U)**: `arith_local` tarda **566 ms** vs `172 ms` en QuickJS-ng (**3,29×**; `~3,5 ns/insn` sin globales), y Full T1 es `5–14,5 %` más rápido que Core T1 sobre el mismo bytecode. *Techo estimado en `arithmetic-loop`*: hasta ~394 ms recuperables sobre `arith_local` sin solapar los 337 ms de V.
3. **Llamadas ordinarias y callback de `sort` (T/X)**: `fib_direct_calls` **124,6 ms** (`121 ns/call` vs `41 ns/call`), `closures_direct_no_capture` **56,1 ms** (`112 ns/call` vs `43 ns/call`), y `RET->LD_UNDEF` domina **63,2 %** de `array-ops` (`607 ms`).
- *No dominante*: GC (`0 %` en 6 cargas, `0,45 %` en `deltablue`, `4,1 %` en `object-shapes`).

### Full T1 (vs Static Hermes)
Mismos tres costes dominantes que Core T1 (ya que el código de VM es compartido y `tools off` no penaliza frente a Core):
1. **Globales/IC (V/AA)**: `313 ms (37,9 %)` en `arithmetic-loop`; millones de fallos en `richards` (`841 ms` vs `179 ms` Hermes) y `deltablue` (`1 367 ms` vs `355 ms` Hermes).
2. **Despacho/aritmética (S/U)**: `arith_local` `513 ms`.
3. **Llamadas/retornos/callback (T/X)**: `fib_recursive` `88 ms` vs `25 ms` Hermes; `closures_direct_no_capture` `51 ms`.

### Orden efectivo recomendado para S–Z

| Orden | Paquete | Justificación cuantitativa | Primera intervención y control de regresión |
|---:|---|---|---|
| **1** | **V** (Globales y propiedades) | Mayor ahorro transversal (Nano, Core, Full): hasta −85,8 % en T0 y −37,9 % en T1 `arithmetic-loop`, −56,1 % en Nano `closures`, y causa de los 6,46 M de fallos IC en `richards`/`deltablue`. | Caché/slot global rápido (incl. T0/Nano o resolución directa de índice global) + diagnóstico de los 6,46 M de fallos de IC en `richards`/`deltablue`. Control: `arith_global` vs `arith_local` y `ctrl_obj_*`. |
| **2** | **S** (Despacho de T0 / núcleo) | Ataca la brecha `3,29×` restante en `arith_local` y la sensibilidad de `dispatch_until` (`Core` vs `Full` `14,5 %`). | Reducir recargas/comprobaciones por opcode en `dispatch_until` y verificar código generado en release. Control: `arith_local` y mezcla de opcodes (`closures_direct_no_capture`, `richards`). |
| **3** | **T** (Llamadas, retornos, closures) | Reduce `92–121 ns/call` hacia `33–43 ns/call` (`fibonacci`, `closures`, `richards`, `deltablue`, `array-ops`). | Aligerar `push_call_from_regs_with_nt` / ventana de registros y retorno en `op::RET` sin asignaciones ni clonaciones innecesarias. Control: `fib_direct_calls`, `closures_direct_no_capture` y `closures_create_only`. |
| **4** | **U** (Aritmética y bucles) | Optimiza el cuerpo entero de `arith_local` una vez aligerados V y S. | Rutas rápidas en `ADD`/`MUL_I8`/`REM_I8` y comparación/salto. Control: bordes `-0`, `NaN`, overflow `Int32`, `BigInt`. |
| **5** | **X** (Arrays, strings, stdlib) | Ataca `array-ops` (`sort` 63,2 % `RET->LD_UNDEF`), `GET_ELEM` en `closures` (`24–38 ms`) y `rope` en `string-build`. | Fast-path de `GET_ELEM` en T0/Nano y de `Array.prototype.sort` con comparador numérico/JS. Control: proxies, índices dispersos y `audit_au1`. |
| **6** | **AA** (Especialización T1) | Aprovecha las mejoras compartidas y remata las tasas de fallo en `richards`/`deltablue` (polimorfismo/transiciones). | Reducir fallos y costes de guarda sin perder presupuesto ni aislamiento. Control: `phase5_tier1`, `deopt_contract`. |
| **7** | **W** (Nano y memoria fija) | Reduce `install_ns` (`200–322 µs`) y verifica `FixedNano` 0-alloc tras S–V. | Barrido `fixed_nano_sweep` y control de símbolos Nano. |
| **8** | **Y** (Asignaciones y GC) | Reduce `install_ns` (`575 µs` / `1 196` allocs en Core) y temporales de `object-shapes`/`deltablue`. | Medición `memory_gc` / `multi_instance` tras T y X. |
| **9** | **Z** (Compilador y bytecode) | Reduce `app-bundle` (`6,3 ms` compilación, `88,9 KiB` `.nbc` vs `53,7 KiB` qjs). | `compile_profile` / `nbc_report`, manteniendo compatibilidad `.nbc` 1.0–1.2. |

**Hallazgo auxiliar para corregir en la Etapa 2**: guardar `last_budget_left` de `run_module` antes de `poll_jobs` (para que `negu --profile-json` y `vm_work_profile` reporten `instructions_executed` real en lugar de `0`), y usar un intervalo primo (`257`) en muestreo diagnóstico.

