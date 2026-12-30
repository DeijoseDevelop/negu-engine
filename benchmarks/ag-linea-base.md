# Línea base AG1–AG7 y atribución de costes por perfil

Informe reproducible de cierre de la etapa **AG** del [plan maestro AG–AQ](../docs/plan-maestro-negu-ventaja-por-perfil.md). Sustenta la ampliación del laboratorio en [ADR-0114](../docs/adr/0114-ampliacion-laboratorio-y-suites-ag.md) y congela la referencia previa a cualquier cambio en los crates del motor (`AH`–`AN`).

## 1. Ficha obligatoria del experimento

| Campo | Contenido |
|---|---|
| **Identidad** | Etapa AG (`AG1`–`AG7`). Commit limpio `eeb4165` (`eeb41656733b298147b47c51d1498a7ee81b81d4`, `workspace_dirty = false`), anterior `e6958cc` (`AF`). Perfiles Nano (T0), Core (T0/T1) y Full (T1) en Linux x86-64. Rivales: MicroQuickJS, Moddable XS (`.xsb`), JerryScript (`v3.0.0`, `.snap`), QuickJS-ng (`v0.19.0`), Boa (`v0.22`), Static Hermes (`2d308461`), JavaScriptCore (`2.52.6`, JIT/`--jitless`) y V8 vía Node (`26.14.0` / `V8 14.6.202.34-node.58`, JIT/`--jitless`). |
| **Criterio previo** | Dos sesiones independientes S1/S2 AB/BA equilibradas (`30` pares carga, `100` pares `startup`), IC simultáneos Bonferroni (`m ≥ 10`, ≥ `25` remuestreos por cola corregida) en tiempo **y** RSS/heap/throughput/primera respuesta; `0` pares inválidos, `100 %` salidas cotejadas; error de sonda de bytes `≤ 1,0 %`; `≥ 90 %` del tiempo de pared del arranque frío explicado en hosts instrumentados. Sin modificar crates del motor. |
| **Resultado** | `negu-lab verify-af`: `23` corridas, `173` cargas, `0` discrepancias. AG1+AG6: `56` corridas emparejadas (`28` parejas × S1/S2), `0` pares inválidos, `0` pares RSS enmascarados, `0` errores de salida. Calibración de bytes: Negu Core/Full `0,0101 %`, QuickJS-ng `0,2402 %` (directa `0,0000 %`, `corrupt_count = 0`). Arranque frío explicado: Nano `97,83 %`, Core `98,64 %`, Full `100,45 %`, QuickJS-ng `96,75 %`. AG4: `7/7` oráculos (`80` comparaciones × S1/S2). AG5: `4/4` apps selladas (`16/16` destinos compatibles, cero tiempos divulgados). AG7: 5 ejes (`17` micro × `7` configs), `vm_work_profile` (ON/OFF) y auditoría de código máquina. |
| **Costes** | Cero cambios en crates del motor (`negu-runtime`, `negu-gc`, `negu-bytecode`, `negu-builtins`, `negu-vm`, `negu-compiler`, `negu-cli`, `crates/negu-engine/src/`). Cero dependencias externas en Rust y `unsafe_code = "deny"`. Datos crudos archivados fuera de Git en `benchmarks/results/ag-baseline/`. |
| **Decisión** | **Adoptar** la línea base AG1–AG7 y `ADR-0114` (propuesto) como referencia de entrada para **Etapa AH (Arranque y primera respuesta)**. Reversión trivial sobre `benchmarks/lab/`, sondas y documentación si fuera necesario. Brechas abiertas documentadas en §4 y §8. |

## 2. Entorno, congelación y trazabilidad

- **Fecha de congelación UTC:** `20261230T141737Z`
- **Commit:** `eeb41656733b298147b47c51d1498a7ee81b81d4` (`git status --short` vacío)
- **CPU / SO / arquitectura:** `AMD Ryzen 7 7730U with Radeon Graphics` · Linux x86-64
- **Toolchains:** `rustc 1.97.1 (8bab26f4f 2026-07-14)` · `gcc (Ubuntu 15.2.0-16ubuntu1) 15.2.0`
- **Aislamiento y cuotas:** `scripts/limit-load.sh` (`CPUQuota=75%` de un núcleo, `nice -n 15`, `MemoryHigh=2G`, `MemoryMax=3G`, `MemorySwapMax=0`, `1` trabajador, una sola carga pesada a la vez)
- **Símbolos prohibidos en Nano:** `check-nano-symbols.sh` salida `0` en `nano` y `mh-nano`.
- **Evidencia archivada (fuera de Git):** `benchmarks/results/ag-baseline/` (`manifest.json`, `dirs.tsv`, `empty_floor.json`, `nano-promises-burst.log`, `ag3/`, `ag4/`, `ag7/`).

### Binarios congelados de Negu

| Binario | Tamaño (B) | SHA-256 (16 hex) | Secciones (`text / data / bss`) |
|---|---:|---|---|
| `nano` | 1 314 464 | `0dfd80c0a3bca204` | `1051933 26904 402` |
| `mh-nano` | 1 315 032 | `c86709e7e88898ee` | `1051981 26904 354` |
| `mh-core` | 2 043 032 | `491c376087727e51` | `1717946 32848 4282` |
| `mh-full` | 2 058 592 | `71aa2973ad4ac420` | `1727410 32920 2946` |
| `negu` | 3 336 504 | `e41797c93535001c` | `2810363 70152 962` |
| `negu-full` | 3 458 816 | `d54b74bcf955f0d3` | `2912163 70528 1194` |
| `empty_host` | 437 864 | `b54bcd42b523385e` | `322299 12008 3538` |
| `negu-lab` | 1 157 848 | `008723f83c07201c` | `913394 21992 546` |
| `phase_bench` | 3 432 320 | `92012d24afa8761c` | `2925048 67000 4146` |
| `phase_bench-full` | 3 474 288 | `0a744ebfcad1d12b` | `2954008 67096 3746` |
| `multi_instance` | 3 406 104 | `54d2411c2007d5be` | `2902068 66408 3122` |
| `multi_instance-full` | 3 430 048 | `fa4612e4de29e24e` | `2916584 66480 826` |
| `persistent_bench` | 3 401 960 | `0a2f3f7fe4c19d3e` | `2898284 66472 2754` |
| `persistent_bench-full` | 3 419 152 | `9438f5ca8297d6c2` | `2907484 66544 1674` |
| `vm_work_profile` | 3 456 648 | `b8c077a78206221e` | `2938512 67232 2730` |
| `vm_work_profile-full` | 3 477 640 | `3b9774e750af736b` | `2951480 67336 1938` |

### Binarios, cargadores y compiladores externos

| Artefacto | Tamaño (B) | SHA-256 (16 hex) |
|---|---:|---|
| `benchmarks/vendor/mquickjs/src/mqjs` | 396 560 | `7750d33ddda82000` |
| `benchmarks/vendor/quickjs-ng/build/qjs` | 1 490 928 | `d2511f2e65231097` |
| `benchmarks/vendor/quickjs-ng/build/qjsc` | 1 461 864 | `153323fe5f4ce132` |
| `benchmarks/vendor/quickjs-ng/build/qjs-bcrun` | 1 452 896 | `82dd00523296247d` |
| `benchmarks/vendor/hermes/build/bin/hermes` | 7 760 600 | `024718d876c9b429` |
| `benchmarks/vendor/hermes/build/bin/hermesc` | 4 760 104 | `e759604b51f0513b` |
| `benchmarks/vendor/boa/src/target/release/boa` | 33 770 456 | `f8c3a4ae1caa8727` |
| `benchmarks/vendor/xs/src/build/bin/lin/release/xst` | 2 298 896 | `691fac2d79929505` |
| `benchmarks/vendor/xs/src/build/bin/lin/release/xsc` | 505 120 | `88201e7d9d1e46b5` |
| `benchmarks/vendor/xs/src/build/bin/lin/release/xs-bcrun` | 2 151 912 | `8844398822ed0c8a` |
| `benchmarks/vendor/jerryscript/build/bin/jerry` | 870 608 | `66b4ed205ea70713` |
| `benchmarks/vendor/jerryscript/build/bin/jerry-snapshot` | 858 328 | `43a5fd36024ea00e` |
| `benchmarks/vendor/tools/jsc-run` | 17 272 | `ae97c7306c822c62` |
| `benchmarks/vendor/tools/v8-node-run` | 16 296 | `e2b1771d2f7dde14` |
| `benchmarks/vendor/tools/empty-bin` | 15 776 | `88b4e751b92585b2` |
| `benchmarks/vendor/tools/rss-run` | 16 672 | `7cfce86f4ca703b4` |
| `benchmarks/vendor/tools/qjs-phase-bench` | 1 461 640 | `53fdf523a8ec0462` |
| `benchmarks/vendor/tools/qjs-multi-instance` | 1 461 608 | `5f6a6c167d504799` |
| `benchmarks/vendor/tools/qjs-persistent-bench` | 1 461 688 | `676c3d51491c49bd` |

Procedencia de Static Hermes (`benchmarks/vendor/hermes/PROVENANCE.txt`):

```text
commit: 2d3084618ed93f82db11d22562c094a76ca9f007
origen: /home/deiver/Documents/Projects/javascript/elur/elur-universal/hermes (rama static_h, clon shallow)
copiado: 2026-12-24T20:12:15Z
--- CMakeCache.txt del build original:
CMAKE_BUILD_TYPE = Release
CMAKE_CXX_COMPILER = /usr/bin/c++
CMAKE_CXX_COMPILER_AR = /usr/bin/gcc-ar-13
CMAKE_CXX_COMPILER_RANLIB = /usr/bin/gcc-ranlib-13
CMAKE_CXX_FLAGS_RELEASE = -O3 -DNDEBUG
CMAKE_C_COMPILER = /usr/bin/cc
CMAKE_C_COMPILER_AR = /usr/bin/gcc-ar-13
CMAKE_C_COMPILER_RANLIB = /usr/bin/gcc-ranlib-13
CMAKE_C_FLAGS_RELEASE = -O3 -DNDEBUG
HERMES_ENABLE_INTL = OFF
CMAKE_CXX_COMPILER-ADVANCED = 1
CMAKE_CXX_COMPILER_AR-ADVANCED = 1
CMAKE_CXX_COMPILER_RANLIB-ADVANCED = 1
CMAKE_CXX_FLAGS_RELEASE-ADVANCED = 1
CMAKE_C_COMPILER-ADVANCED = 1
CMAKE_C_COMPILER_AR-ADVANCED = 1
CMAKE_C_COMPILER_RANLIB-ADVANCED = 1
CMAKE_C_FLAGS_RELEASE-ADVANCED = 1
```

> **Nota sobre `phase_bench`:** tras congelar `eeb4165`, se añadieron las opciones diagnósticas `--noop` y `--single-shot` únicamente a las sondas `phase_bench.rs` y `qjs-phase-bench.c` para auditar el arranque frío de un solo disparo en §5.2; los binarios cronometrados de AG1/AG6/AG4/AG7 (`nano`, `mh-*`, `negu`, `negu-full`, `qjs-bcrun`) no fueron recompilados ni modificados.

## 3. AG2 — Verificación del laboratorio y reproducción de AF

- [ADR-0114](../docs/adr/0114-ampliacion-laboratorio-y-suites-ag.md) añade `MetricDirection`, `MetricComparison`, `effective_bootstrap(req, m) = máx(req, 10 000, 1 000 · m)`, protección estricta contra denominador cero, IC simultáneo Bonferroni en RSS (`rss_ci_bonf`, sin tope de 2 000 muestras), detección `masked_by_launcher`, `BinaryKind::Raw`, `--negu-compiler`, trazabilidad completa en `environment.json`, `analyze-pairs` y `verify-af`.
- Pruebas unitarias de `negu-lab`: **`22/22`** aprobadas (incluye datos idénticos, mejora conocida, regresión, par incompleto, denominador cero y RSS enmascarada por lanzador).
- Reproducción exacta de la certificación previa: `target/release/negu-lab verify-af` → **`OK (23 corridas, 173 cargas recalculadas con 0 discrepancias)`**.

## 4. AG1 y AG6 — Series emparejadas S1 y S2

- **Suelo de proceso vacío (`n = 100`):** `empty-bin` (C) **`708,2 µs`** (p95 `882,6 µs`, RSS mediana **`1 408 KiB`**); `empty_host` (Rust) **`944,5 µs`** (p95 `1297,6 µs`, RSS mediana **`2 190 KiB`**). El suelo vacío de Rust añade `+236,3 µs` y `+782 KiB` antes de cargar cualquier motor.
- **Rechazo controlado en Nano (`promises-burst`):** salida `rc = 1`, `UncaughtException { name: "ReferenceError", message: "Promise is not defined" }` (`nano-promises-burst.log`).
- **Integridad global:** `56` corridas completadas, `0` pares inválidos, `0` pares con RSS enmascarado por lanzador, `0` discrepancias de salida.
- **Nota sobre `p99*`:** en las cargas sostenidas con `n = 30`, `p99` es descriptivo.
- **Nota sobre `V8-Node*`:** el adaptador ejecuta V8 `14.6.202.34-node.58` dentro de Node.js `v26.14.0` (`v8-node-run.c` + `v8-node-preload.cjs`); incluye sobrecoste de arranque y memoria base del runtime de Node.js. **No** equivale a `d8` aislado.

### 4.1 Resumen de las 28 parejas (S1 y S2)

Los recuentos indican `victorias confirmadas Bonferroni (medianas < 1,0×)`.

| Pareja | Host | Suite (cargas) | Modo | Tiempo S1 | Tiempo S2 | RSS S1 | RSS S2 | Arranque S1 / S2 | Invál. / Enmascarados |
|---|---|---|---|---:|---:|---:|---:|---:|---:|
| Nano / MicroQuickJS | CLI/bin | base (10) | bytecode | 0/10 (3) | 0/10 (2) | 0/10 (4) | 0/10 (4) | 1,490× / 1,520× | 0 / 0 |
| Nano / Moddable XS (.xsb) | CLI/bin | base (10) | bytecode | 0/10 (9) | 0/10 (9) | 0/10 (10) | 0/10 (10) | 0,037× / 0,035× | 0 / 0 |
| Nano / JerryScript (.snap) | CLI/bin | base (10) | bytecode | 0/10 (8) | 0/10 (8) | 0/10 (0) | 0/10 (0) | 1,289× / 1,401× | 0 / 0 |
| Core / QuickJS-ng | CLI/bin | base (10) | bytecode | 0/10 (2) | 0/10 (2) | 0/10 (2) | 0/10 (2) | 1,603× / 1,571× | 0 / 0 |
| Core / QuickJS-ng | CLI/bin | base (10) | source | 0/10 (2) | 0/10 (2) | 0/10 (2) | 0/10 (2) | 1,389× / 1,344× | 0 / 0 |
| Core / Boa | CLI/bin | base (10) | source | 0/10 (10) | 0/10 (10) | 0/10 (10) | 0/10 (10) | 0,377× / 0,381× | 0 / 0 |
| Full / Static Hermes | CLI/bin | base (10) | bytecode | 0/10 (3) | 0/10 (3) | 0/10 (10) | 0/10 (10) | 0,463× / 0,511× | 0 / 0 |
| Full / Static Hermes | CLI/bin | base (10) | source | 0/10 (3) | 0/10 (3) | 0/10 (10) | 0/10 (10) | 0,417× / 0,460× | 0 / 0 |
| Full / Core | CLI/bin | base (10) | bytecode | 0/10 (5) | 0/10 (7) | 0/10 (0) | 0/10 (0) | 1,014× / 1,013× | 0 / 0 |
| Nano / MicroQuickJS | CLI/bin | extended (5) | bytecode | 0/5 (0) | 0/5 (0) | 0/5 (0) | 0/5 (0) | — | 0 / 0 |
| Nano / Moddable XS (.xsb) | CLI/bin | extended (5) | bytecode | 0/5 (5) | 0/5 (5) | 0/5 (5) | 0/5 (5) | — | 0 / 0 |
| Nano / JerryScript (.snap) | CLI/bin | extended (5) | bytecode | 0/5 (0) | 0/5 (0) | 0/5 (0) | 0/5 (0) | — | 0 / 0 |
| Core / QuickJS-ng | CLI/bin | extended (6) | bytecode | 0/6 (0) | 0/6 (0) | 0/6 (0) | 0/6 (0) | — | 0 / 0 |
| Core / QuickJS-ng | CLI/bin | extended (6) | source | 0/6 (0) | 0/6 (0) | 0/6 (0) | 0/6 (0) | — | 0 / 0 |
| Core / Boa | CLI/bin | extended (6) | source | 0/6 (6) | 0/6 (6) | 0/6 (6) | 0/6 (6) | — | 0 / 0 |
| Full / Static Hermes | CLI/bin | extended (6) | bytecode | 0/6 (6) | 0/6 (6) | 0/6 (6) | 0/6 (6) | — | 0 / 0 |
| Full / Static Hermes | CLI/bin | extended (6) | source | 0/6 (6) | 0/6 (6) | 0/6 (6) | 0/6 (6) | — | 0 / 0 |
| Full / Core | CLI/bin | extended (6) | bytecode | 0/6 (2) | 0/6 (2) | 0/6 (0) | 0/6 (0) | — | 0 / 0 |
| mh-nano / MicroQuickJS | minimal_host | base (10) | bytecode | 0/10 (2) | 0/10 (2) | 0/10 (4) | 0/10 (4) | 1,503× / 1,488× | 0 / 0 |
| mh-core / qjs-bcrun | minimal_host | base (10) | bytecode | 0/10 (2) | 0/10 (2) | 0/10 (2) | 0/10 (2) | 1,440× / 1,422× | 0 / 0 |
| mh-full / Static Hermes | minimal_host | base (10) | bytecode | 0/10 (3) | 0/10 (3) | 0/10 (10) | 0/10 (10) | 0,454× / 0,456× | 0 / 0 |
| mh-nano / MicroQuickJS | minimal_host | extended (5) | bytecode | 0/5 (0) | 0/5 (0) | 0/5 (0) | 0/5 (0) | — | 0 / 0 |
| mh-core / qjs-bcrun | minimal_host | extended (6) | bytecode | 0/6 (0) | 0/6 (0) | 0/6 (0) | 0/6 (0) | — | 0 / 0 |
| mh-full / Static Hermes | minimal_host | extended (6) | bytecode | 0/6 (6) | 0/6 (6) | 0/6 (6) | 0/6 (6) | — | 0 / 0 |
| Full / JSC (JIT) | AG6 | base (10) | source | 0/10 (3) | 0/10 (3) | 0/10 (10) | 0/10 (10) | 0,231× / 0,233× | 0 / 0 |
| Full / JSC (--jitless) | AG6 | base (10) | source | 0/10 (3) | 0/10 (3) | 0/10 (10) | 0/10 (10) | 0,245× / 0,243× | 0 / 0 |
| Full / V8-Node (JIT)* | AG6 | base (10) | source | 0/10 (3) | 0/10 (3) | 0/10 (10) | 0/10 (10) | 0,081× / 0,084× | 0 / 0 |
| Full / V8-Node (--jitless)* | AG6 | base (10) | source | 0/10 (3) | 0/10 (3) | 0/10 (10) | 0/10 (10) | 0,073× / 0,072× | 0 / 0 |

### 4.2 Matriz AG6 de adaptadores y celdas `sin evidencia`

| Motor / Adaptador | Revisión fijada | Licencia | Modo / Formato | Estado |
|---|---|---|---|---|
| MicroQuickJS | `7dbcb772e337` | MIT | `mqjs --memory-limit 64M -b` (`.bc`) | Validado (S1/S2 base + ext) |
| Moddable XS | `5ecb509b60e8` | GPL-3.0 / LGPL-3.0 | `xsc -p -e` (`mx32bitID=1`, `mxKeysGarbageCollection=1`, `.xsb` `17.9.3`) + `xs-bcrun` | Validado (`16/16`, S1/S2 base + ext) |
| JerryScript | `v3.0.0` (`50200152feb7`) | Apache-2.0 | `JERRY_CPOINTER_32_BIT=ON`, `JERRY_GLOBAL_HEAP_SIZE=65536`, `jerry-snapshot` (`.snap`) | Validado (`16/16`, S1/S2 base + ext) |
| QuickJS-ng | `v0.19.0` | MIT | `qjsc -b -s` + `qjs-bcrun` (`.bc`) y `qjs` (fuente) | Validado (S1/S2 base + ext) |
| Boa | `v0.22` | Unlicense / MIT | `boa --test262-object` (fuente) | Validado (S1/S2 base + ext) |
| Static Hermes | `2d3084618ed9` | MIT | `hermesc -emit-binary -O` (`.hbc`) y `hermes` (fuente) | Validado (S1/S2 base + ext) |
| JavaScriptCore | `libjavascriptcoregtk-4.1` `2.52.6` | LGPL-2.0 / BSD-2-Clause | `jsc-run` (fuente, JIT y `--jitless` separados) | Validado (`16/16` compat; S1/S2 base) |
| V8 (vía Node.js) | `node 26.14.0` / `V8 14.6.202.34-node.58` | MIT / BSD-3-Clause | `v8-node-run` + `v8-node-preload.cjs` (fuente, JIT y `--jitless`) | Validado con salvedad Node (`16/16` compat; S1/S2 base) |
| V8 (`d8` aislado) | — | BSD-3-Clause | — | **`sin evidencia`** (no hay binario `d8` compilado ni empaquetado en la estación) |
| SpiderMonkey | `libmozjs-140-0` (runtime instalado) | MPL-2.0 | — | **`sin evidencia`** (falta shell `js` y paquete `-dev` para construir cargador C++) |

### 4.3 Detalle por carga de las parejas principales (suite `base`)

#### Nano T0 vs. MicroQuickJS (`bytecode`, binario `nano`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 0,847 | 1,262 | 1,490× (0,24 / 1,70 / 1,86) | [1,420, 1,554] | [1,383, 1,581] | 1,520× | [1,459, 1,580] | 1 972 / 2 988 | 1,515× [1,515, 1,515] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `fibonacci` | 30 | 48,965 | 48,858 | 0,998× (24,85 / 75,07 / 193,10) | [0,951, 2,760] | [0,944, 2,839] | 1,590× | [0,955, 2,981] | 1 972 / 3 052 | 1,548× [1,515, 1,580] | inconclusive / inconclusive | confirmed_regression / confirmed_regression |
| `arithmetic-loop` | 30 | 309,764 | 515,496 | 1,664× (24,34 / 567,03 / 598,75) | [1,648, 1,705] | [1,632, 1,736] | 1,654× | [1,642, 1,688] | 1 972 / 2 988 | 1,515× [1,515, 1,600] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `string-build` | 30 | 1460,046 | 9,782 | 0,007× (1,64 / 36,61 / 36,90) | [0,007, 0,007] | [0,007, 0,008] | 0,005× | [0,005, 0,006] | 67 380 / 6 772 | 0,101× [0,099, 0,101] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 500,022 | 302,860 | 0,606× (4,76 / 320,70 / 327,08) | [0,602, 0,611] | [0,600, 0,613] | 0,607× | [0,601, 0,612] | 26 050 / 10 774 | 0,414× [0,408, 0,415] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 59,752 | 126,090 | 2,110× (26,21 / 153,73 / 154,29) | [1,764, 3,109] | [1,755, 3,151] | 1,713× | [1,679, 1,776] | 33 332 / 20 908 | 0,627× [0,627, 0,631] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 22,706 | 76,947 | 3,389× (23,87 / 80,32 / 82,49) | [2,228, 3,459] | [1,253, 3,495] | 3,468× | [2,816, 3,682] | 2 100 / 3 372 | 1,606× [1,606, 1,686] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `app-bundle` | 30 | 1,272 | 2,440 | 1,918× (0,34 / 3,04 / 3,49) | [1,710, 2,056] | [1,584, 2,121] | 1,938× | [1,811, 2,273] | 2 226 / 3 500 | 1,572× [1,558, 1,626] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `richards` | 30 | 315,018 | 1021,263 | 3,242× (29,75 / 1061,39 / 1064,38) | [3,225, 3,304] | [3,213, 3,317] | 3,246× | [3,022, 3,333] | 2 866 / 3 244 | 1,132× [1,130, 1,179] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `deltablue` | 30 | 635,955 | 1510,767 | 2,376× (21,16 / 1574,25 / 1587,83) | [2,327, 2,464] | [2,307, 2,513] | 2,529× | [2,503, 2,603] | 52 276 / 4 268 | 0,082× [0,082, 0,084] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Nano T0 vs. Moddable XS (`bytecode .xsb`, binario `nano`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 36,200 | 1,349 | 0,037× (0,28 / 2,44 / 12,34) | [0,025, 0,044] | [0,025, 0,045] | 0,035× | [0,020, 0,036] | 52 846 / 2 988 | 0,057× [0,057, 0,058] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 253,602 | 78,823 | 0,311× (9,64 / 100,01 / 127,67) | [0,295, 0,319] | [0,280, 0,328] | 0,327× | [0,323, 0,331] | 52 820 / 2 988 | 0,057× [0,056, 0,057] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 9880,168 | 526,529 | 0,053× (13,58 / 574,33 / 669,12) | [0,053, 0,054] | [0,053, 0,054] | 0,054× | [0,053, 0,055] | 52 814 / 2 988 | 0,057× [0,056, 0,057] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 3886,968 | 11,133 | 0,003× (2,17 / 38,08 / 39,23) | [0,003, 0,003] | [0,003, 0,003] | 0,003× | [0,003, 0,003] | 69 190 / 6 700 | 0,097× [0,097, 0,099] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 2022,559 | 313,931 | 0,155× (8,02 / 341,11 / 346,38) | [0,152, 0,157] | [0,151, 0,158] | 0,158× | [0,156, 0,159] | 69 184 / 10 680 | 0,154× [0,154, 0,156] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 616,359 | 133,695 | 0,217× (26,34 / 159,96 / 161,35) | [0,210, 0,252] | [0,209, 0,254] | 0,210× | [0,204, 0,246] | 52 820 / 20 940 | 0,396× [0,395, 0,399] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 694,089 | 78,258 | 0,113× (3,28 / 83,12 / 161,16) | [0,111, 0,118] | [0,110, 0,119] | 0,113× | [0,078, 0,117] | 52 848 / 3 372 | 0,064× [0,063, 0,064] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 35,010 | 2,765 | 0,079× (0,36 / 3,51 / 20,37) | [0,046, 0,087] | [0,046, 0,089] | 0,053× | [0,040, 0,077] | 52 984 / 3 500 | 0,066× [0,066, 0,066] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 1289,674 | 1086,738 | 0,843× (35,43 / 1233,92 / 1326,93) | [0,836, 0,854] | [0,829, 0,862] | 0,859× | [0,838, 0,876] | 52 844 / 3 244 | 0,061× [0,061, 0,063] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 1602,100 | 1626,041 | 1,015× (64,69 / 1771,54 / 1919,13) | [0,993, 1,025] | [0,985, 1,032] | 1,034× | [1,013, 1,044] | 52 944 / 4 380 | 0,083× [0,081, 0,083] | inconclusive / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Nano T0 vs. JerryScript `v3.0.0` (`snapshot .snap`, binario `nano`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 0,995 | 1,282 | 1,289× (0,31 / 2,21 / 33,44) | [1,221, 1,381] | [1,174, 1,416] | 1,401× | [1,357, 1,433] | 2 644 / 2 988 | 1,130× [1,121, 1,158] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `fibonacci` | 30 | 81,830 | 74,766 | 0,914× (23,86 / 79,60 / 84,38) | [0,654, 0,937] | [0,639, 0,946] | 0,934× | [0,899, 1,353] | 2 574 / 2 988 | 1,161× [1,117, 1,195] | confirmed_simultaneous / inconclusive | confirmed_regression / confirmed_regression |
| `arithmetic-loop` | 30 | 1061,194 | 559,460 | 0,527× (29,27 / 579,42 / 581,24) | [0,519, 0,536] | [0,512, 0,540] | 0,513× | [0,506, 0,520] | 2 616 / 2 988 | 1,142× [1,118, 1,202] | confirmed_simultaneous / confirmed_simultaneous | confirmed_regression / confirmed_regression |
| `string-build` | 30 | 277,887 | 11,112 | 0,040× (1,80 / 37,08 / 37,92) | [0,039, 0,044] | [0,038, 0,045] | 0,043× | [0,039, 0,047] | 3 154 / 6 764 | 2,145× [2,086, 2,232] | confirmed_simultaneous / confirmed_simultaneous | confirmed_regression / confirmed_regression |
| `array-ops` | 30 | 504,042 | 316,162 | 0,627× (7,00 / 344,02 / 349,33) | [0,620, 0,633] | [0,615, 0,636] | 0,629× | [0,624, 0,658] | 10 410 / 10 678 | 1,026× [1,019, 1,046] | confirmed_simultaneous / confirmed_simultaneous | inconclusive / confirmed_regression |
| `object-shapes` | 30 | 238,862 | 154,632 | 0,647× (28,74 / 170,79 / 172,26) | [0,530, 0,673] | [0,522, 0,684] | 0,586× | [0,575, 0,699] | 15 976 / 20 908 | 1,309× [1,300, 1,317] | confirmed_simultaneous / confirmed_simultaneous | confirmed_regression / confirmed_regression |
| `closures` | 30 | 172,389 | 81,193 | 0,471× (5,00 / 89,91 / 123,59) | [0,459, 0,552] | [0,455, 0,565] | 0,465× | [0,324, 0,543] | 2 654 / 3 372 | 1,271× [1,234, 1,285] | confirmed_simultaneous / confirmed_simultaneous | confirmed_regression / confirmed_regression |
| `app-bundle` | 30 | 2,515 | 2,798 | 1,113× (0,48 / 3,34 / 3,69) | [1,034, 1,172] | [0,992, 1,231] | 1,171× | [1,046, 1,292] | 2 792 / 3 500 | 1,254× [1,236, 1,283] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `richards` | 30 | 1370,334 | 1090,977 | 0,796× (20,76 / 1148,47 / 1170,11) | [0,785, 0,802] | [0,782, 0,805] | 0,806× | [0,792, 0,815] | 2 624 / 3 244 | 1,236× [1,220, 1,277] | confirmed_simultaneous / confirmed_simultaneous | confirmed_regression / confirmed_regression |
| `deltablue` | 30 | 2273,736 | 1608,157 | 0,707× (34,60 / 1707,20 / 1856,23) | [0,702, 0,720] | [0,700, 0,726] | 0,709× | [0,703, 0,721] | 2 666 / 4 268 | 1,601× [1,571, 1,651] | confirmed_simultaneous / confirmed_simultaneous | confirmed_regression / confirmed_regression |

#### Core T1 vs. QuickJS-ng (`bytecode`, CLI `negu`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 1,345 | 2,155 | 1,603× (0,44 / 2,74 / 3,34) | [1,486, 1,674] | [1,441, 1,699] | 1,571× | [1,511, 1,635] | 3 228 / 4 278 | 1,325× [1,297, 1,335] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `fibonacci` | 30 | 36,327 | 84,401 | 2,323× (5,96 / 95,90 / 96,90) | [1,484, 2,538] | [1,450, 2,650] | 2,713× | [1,469, 2,769] | 3 290 / 4 336 | 1,318× [1,293, 1,354] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `arithmetic-loop` | 30 | 302,503 | 655,880 | 2,168× (28,18 / 693,15 / 709,93) | [2,123, 2,204] | [2,109, 2,221] | 2,138× | [2,113, 2,173] | 3 224 / 4 224 | 1,310× [1,269, 1,322] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `string-build` | 30 | 8,767 | 12,715 | 1,450× (1,61 / 41,72 / 42,38) | [1,385, 1,554] | [1,356, 1,609] | 1,477× | [1,414, 1,560] | 3 740 / 8 108 | 2,168× [2,085, 2,190] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `array-ops` | 30 | 428,022 | 363,050 | 0,848× (25,16 / 381,26 / 392,84) | [0,802, 0,867] | [0,783, 0,873] | 0,806× | [0,801, 0,869] | 26 642 / 12 124 | 0,455× [0,453, 0,458] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 164,675 | 121,617 | 0,739× (12,73 / 150,96 / 152,00) | [0,704, 0,845] | [0,700, 0,892] | 0,882× | [0,776, 0,902] | 33 198 / 22 392 | 0,674× [0,669, 0,677] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 33,492 | 94,006 | 2,807× (4,48 / 100,20 / 102,32) | [1,699, 3,135] | [1,669, 3,176] | 3,082× | [1,659, 3,184] | 3 476 / 4 820 | 1,387× [1,340, 1,411] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `app-bundle` | 30 | 2,243 | 3,487 | 1,554× (0,54 / 4,78 / 24,55) | [1,447, 1,700] | [1,414, 1,751] | 1,734× | [1,618, 1,857] | 3 608 / 4 990 | 1,383× [1,352, 1,410] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `richards` | 30 | 583,165 | 785,932 | 1,348× (23,81 / 850,43 / 1487,63) | [1,330, 1,365] | [1,324, 1,373] | 1,367× | [1,310, 1,407] | 3 348 / 4 850 | 1,449× [1,420, 1,507] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `deltablue` | 30 | 1107,732 | 1360,136 | 1,228× (47,74 / 1416,79 / 1458,31) | [1,209, 1,238] | [1,202, 1,244] | 1,226× | [1,209, 1,246] | 3 600 / 5 966 | 1,657× [1,611, 1,695] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |

#### Core T1 vs. QuickJS-ng (`source`, CLI `negu`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 1,619 | 2,248 | 1,389× (0,55 / 28,60 / 31,95) | [1,288, 1,457] | [1,259, 1,492] | 1,344× | [1,273, 1,461] | 3 466 / 5 038 | 1,454× [1,428, 1,467] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `fibonacci` | 30 | 34,859 | 83,745 | 2,402× (4,99 / 90,07 / 92,34) | [1,420, 2,586] | [1,382, 2,638] | 2,500× | [1,437, 2,690] | 3 458 / 5 012 | 1,449× [1,429, 1,475] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `arithmetic-loop` | 30 | 300,489 | 650,995 | 2,166× (24,77 / 674,89 / 690,61) | [2,114, 2,208] | [2,097, 2,221] | 2,134× | [2,107, 2,164] | 3 444 / 4 978 | 1,445× [1,418, 1,479] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `string-build` | 30 | 9,113 | 13,163 | 1,444× (3,10 / 40,92 / 42,57) | [1,354, 1,582] | [1,319, 1,692] | 1,445× | [1,336, 1,534] | 3 750 / 8 820 | 2,352× [2,280, 2,447] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `array-ops` | 30 | 426,115 | 365,846 | 0,859× (18,75 / 379,98 / 385,81) | [0,833, 0,875] | [0,803, 0,878] | 0,865× | [0,805, 0,876] | 26 924 / 12 872 | 0,478× [0,475, 0,482] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 169,867 | 121,685 | 0,716× (24,61 / 152,28 / 155,16) | [0,700, 0,885] | [0,692, 0,953] | 0,899× | [0,882, 1,007] | 33 396 / 23 124 | 0,692× [0,690, 0,695] | confirmed_simultaneous / confirmed_improvement | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 36,722 | 93,506 | 2,546× (6,91 / 105,26 / 108,39) | [1,702, 2,923] | [1,667, 3,089] | 3,046× | [1,637, 3,116] | 3 760 / 5 552 | 1,477× [1,439, 1,501] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `app-bundle` | 30 | 8,151 | 10,918 | 1,339× (1,12 / 38,04 / 39,40) | [1,233, 1,412] | [1,175, 1,439] | 1,261× | [1,162, 1,355] | 4 150 / 8 738 | 2,106× [2,056, 2,148] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `richards` | 30 | 583,002 | 786,587 | 1,349× (24,27 / 904,42 / 1002,47) | [1,332, 1,366] | [1,324, 1,374] | 1,344× | [1,309, 1,415] | 3 590 / 5 808 | 1,618× [1,596, 1,629] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `deltablue` | 30 | 1118,402 | 1353,767 | 1,210× (40,88 / 1402,40 / 1477,43) | [1,188, 1,231] | [1,179, 1,240] | 1,224× | [1,204, 1,237] | 3 772 / 6 740 | 1,787× [1,745, 1,833] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |

#### Core T1 vs. Boa (`source`, CLI `negu`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 4,838 | 1,823 | 0,377× (0,36 / 2,53 / 34,18) | [0,364, 0,393] | [0,358, 0,400] | 0,381× | [0,368, 0,392] | 16 084 / 5 014 | 0,312× [0,306, 0,315] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 237,769 | 79,571 | 0,335× (26,80 / 96,70 / 119,61) | [0,231, 0,360] | [0,229, 0,368] | 0,366× | [0,339, 0,368] | 16 108 / 5 000 | 0,310× [0,306, 0,313] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 10106,073 | 617,966 | 0,061× (6,37 / 644,77 / 656,73) | [0,061, 0,061] | [0,061, 0,062] | 0,061× | [0,061, 0,063] | 16 178 / 5 006 | 0,309× [0,303, 0,313] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 384,185 | 11,416 | 0,030× (0,69 / 36,72 / 37,03) | [0,029, 0,030] | [0,029, 0,031] | 0,029× | [0,029, 0,029] | 17 002 / 8 786 | 0,517× [0,512, 0,523] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 1974,897 | 333,087 | 0,169× (23,91 / 364,03 / 383,46) | [0,167, 0,179] | [0,167, 0,180] | 0,169× | [0,166, 0,181] | 27 454 / 12 844 | 0,468× [0,464, 0,473] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 710,386 | 114,206 | 0,161× (3,51 / 140,65 / 143,50) | [0,159, 0,163] | [0,159, 0,164] | 0,161× | [0,159, 0,165] | 51 134 / 23 060 | 0,451× [0,448, 0,452] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 737,202 | 89,173 | 0,121× (2,68 / 91,59 / 92,38) | [0,117, 0,123] | [0,116, 0,123] | 0,120× | [0,116, 0,123] | 17 060 / 5 532 | 0,324× [0,319, 0,327] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 18,631 | 8,822 | 0,474× (0,38 / 34,65 / 37,87) | [0,451, 0,482] | [0,263, 0,487] | 0,466× | [0,432, 0,487] | 19 888 / 8 744 | 0,440× [0,436, 0,444] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 2138,259 | 758,809 | 0,355× (21,56 / 783,84 / 797,49) | [0,348, 0,358] | [0,345, 0,358] | 0,357× | [0,346, 0,361] | 17 462 / 5 792 | 0,332× [0,326, 0,336] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 4615,800 | 1288,000 | 0,279× (14,88 / 1309,83 / 1315,09) | [0,278, 0,281] | [0,276, 0,282] | 0,279× | [0,276, 0,282] | 19 386 / 6 774 | 0,349× [0,345, 0,354] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |

#### Full T1 vs. Static Hermes (`bytecode`, CLI `negu-full`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 4,634 | 2,146 | 0,463× (0,52 / 2,95 / 32,95) | [0,442, 0,493] | [0,433, 0,508] | 0,511× | [0,495, 0,524] | 9 644 / 4 328 | 0,449× [0,445, 0,453] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 27,988 | 82,181 | 2,936× (22,22 / 87,12 / 88,13) | [1,611, 3,218] | [1,163, 3,319] | 3,076× | [1,119, 3,270] | 9 710 / 4 366 | 0,450× [0,440, 0,461] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 501,365 | 668,280 | 1,333× (23,71 / 686,12 / 689,74) | [1,305, 1,354] | [1,298, 1,358] | 1,291× | [1,276, 1,361] | 9 644 / 4 296 | 0,445× [0,439, 0,454] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 9,749 | 12,389 | 1,271× (2,19 / 40,74 / 41,04) | [1,130, 1,361] | [1,085, 1,430] | 1,254× | [1,113, 1,303] | 12 304 / 8 214 | 0,668× [0,662, 0,682] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 895,008 | 352,017 | 0,393× (28,40 / 378,20 / 380,79) | [0,375, 0,404] | [0,373, 0,406] | 0,409× | [0,379, 0,414] | 18 684 / 12 302 | 0,658× [0,646, 0,664] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 70,464 | 117,772 | 1,671× (25,81 / 149,51 / 159,42) | [1,598, 2,459] | [1,576, 2,807] | 1,665× | [1,618, 2,622] | 32 260 / 22 542 | 0,699× [0,696, 0,701] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 32,008 | 88,396 | 2,762× (3,55 / 94,03 / 105,32) | [1,604, 2,878] | [1,568, 2,922] | 1,664× | [1,528, 2,852] | 9 848 / 4 986 | 0,506× [0,502, 0,512] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 4,664 | 3,685 | 0,790× (0,65 / 4,66 / 23,26) | [0,752, 0,857] | [0,733, 0,890] | 0,815× | [0,707, 0,917] | 9 684 / 5 142 | 0,531× [0,525, 0,540] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 231,872 | 831,921 | 3,588× (68,58 / 1096,82 / 1106,97) | [3,376, 3,722] | [3,307, 3,828] | 3,572× | [3,500, 3,725] | 10 012 / 5 022 | 0,502× [0,491, 0,510] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 483,887 | 1375,342 | 2,842× (62,29 / 1503,47 / 1609,07) | [2,775, 2,881] | [2,754, 2,905] | 2,834× | [2,766, 3,076] | 14 116 / 5 984 | 0,424× [0,415, 0,429] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Full T1 vs. Static Hermes (`source`, CLI `negu-full`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 5,186 | 2,164 | 0,417× (0,48 / 2,86 / 30,13) | [0,396, 0,435] | [0,391, 0,447] | 0,460× | [0,448, 0,475] | 11 908 / 4 960 | 0,417× [0,415, 0,420] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 27,618 | 83,043 | 3,007× (21,65 / 90,65 / 91,27) | [1,643, 3,146] | [1,408, 3,203] | 3,117× | [1,104, 3,394] | 11 928 / 5 006 | 0,420× [0,415, 0,424] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 500,695 | 662,263 | 1,323× (20,99 / 691,41 / 695,38) | [1,305, 1,349] | [1,299, 1,357] | 1,280× | [1,272, 1,320] | 11 960 / 5 066 | 0,424× [0,419, 0,429] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 10,398 | 12,654 | 1,217× (1,48 / 39,03 / 41,50) | [1,132, 1,275] | [1,097, 1,320] | 1,211× | [1,161, 1,329] | 14 616 / 8 990 | 0,615× [0,603, 0,621] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 908,450 | 360,119 | 0,396× (33,35 / 449,69 / 808,48) | [0,373, 0,403] | [0,368, 0,406] | 0,405× | [0,377, 0,415] | 20 996 / 12 932 | 0,616× [0,612, 0,620] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 73,371 | 117,429 | 1,600× (9,33 / 149,18 / 154,55) | [1,550, 1,735] | [1,540, 2,327] | 1,667× | [1,608, 2,576] | 34 526 / 23 196 | 0,672× [0,667, 0,675] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 35,564 | 87,965 | 2,473× (5,17 / 94,46 / 96,50) | [1,584, 2,724] | [1,535, 2,778] | 2,811× | [1,504, 2,886] | 12 150 / 5 612 | 0,462× [0,456, 0,468] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 51,146 | 11,453 | 0,224× (2,24 / 39,48 / 41,45) | [0,171, 0,316] | [0,165, 0,336] | 0,242× | [0,156, 0,293] | 17 400 / 8 844 | 0,508× [0,504, 0,512] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 253,840 | 829,323 | 3,267× (46,15 / 1078,64 / 1145,54) | [3,215, 3,495] | [3,160, 3,588] | 3,507× | [3,179, 3,568] | 12 660 / 5 868 | 0,464× [0,458, 0,470] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 494,697 | 1347,722 | 2,724× (55,38 / 1509,69 / 1685,20) | [2,688, 2,768] | [2,671, 2,784] | 2,741× | [2,688, 2,893] | 17 400 / 6 728 | 0,387× [0,381, 0,393] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Full T1 vs. Core T1 (`bytecode`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 1,877 | 1,903 | 1,014× (0,31 / 2,69 / 31,37) | [0,972, 1,048] | [0,949, 1,070] | 1,013× | [0,944, 1,094] | 4 280 / 4 326 | 1,011× [1,002, 1,025] | inconclusive / inconclusive | inconclusive / inconclusive |
| `fibonacci` | 30 | 80,102 | 78,103 | 0,975× (1,99 / 80,54 / 86,70) | [0,957, 1,127] | [0,950, 1,397] | 0,959× | [0,664, 0,996] | 4 350 / 4 394 | 1,010× [0,992, 1,028] | inconclusive / inconclusive | inconclusive / inconclusive |
| `arithmetic-loop` | 30 | 617,095 | 623,705 | 1,011× (20,87 / 648,56 / 653,91) | [1,003, 1,024] | [0,999, 1,035] | 1,017× | [1,000, 1,053] | 4 226 / 4 304 | 1,018× [1,005, 1,037] | inconclusive / inconclusive | inconclusive / inconclusive |
| `string-build` | 30 | 12,042 | 11,387 | 0,946× (1,50 / 38,20 / 41,33) | [0,898, 0,993] | [0,445, 1,021] | 0,964× | [0,911, 1,035] | 8 134 / 8 348 | 1,026× [1,006, 1,039] | confirmed_improvement / inconclusive | inconclusive / inconclusive |
| `array-ops` | 30 | 332,640 | 336,053 | 1,010× (28,74 / 362,83 / 364,66) | [0,936, 1,069] | [0,927, 1,075] | 0,985× | [0,921, 1,064] | 12 192 / 12 318 | 1,010× [1,001, 1,016] | inconclusive / inconclusive | inconclusive / inconclusive |
| `object-shapes` | 30 | 113,755 | 110,962 | 0,975× (4,85 / 139,36 / 140,92) | [0,964, 1,007] | [0,960, 1,017] | 0,969× | [0,948, 0,985] | 22 350 / 22 578 | 1,010× [1,005, 1,015] | inconclusive / inconclusive | inconclusive / inconclusive |
| `closures` | 30 | 89,685 | 84,650 | 0,944× (1,49 / 87,35 / 87,48) | [0,936, 0,954] | [0,932, 0,959] | 0,954× | [0,932, 0,978] | 4 820 / 4 966 | 1,030× [1,017, 1,055] | confirmed_simultaneous / inconclusive | confirmed_regression / inconclusive |
| `app-bundle` | 30 | 3,355 | 3,645 | 1,086× (0,55 / 30,64 / 42,89) | [0,967, 1,163] | [0,914, 1,211] | 0,971× | [0,848, 1,147] | 5 000 / 5 172 | 1,034× [1,017, 1,052] | inconclusive / inconclusive | confirmed_regression / inconclusive |
| `richards` | 30 | 758,155 | 792,997 | 1,046× (42,72 / 927,83 / 1044,47) | [1,035, 1,087] | [1,030, 1,100] | 1,040× | [1,021, 1,067] | 4 834 / 4 980 | 1,030× [1,007, 1,056] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `deltablue` | 30 | 1315,161 | 1313,900 | 0,999× (58,99 / 1416,19 / 1614,27) | [0,991, 1,012] | [0,988, 1,032] | 0,995× | [0,989, 1,011] | 5 966 / 6 052 | 1,014× [1,000, 1,034] | inconclusive / inconclusive | inconclusive / inconclusive |

#### Host mínimo `mh-nano` vs. MicroQuickJS (`bytecode`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 0,728 | 1,095 | 1,503× (0,15 / 1,54 / 31,84) | [1,466, 1,542] | [1,440, 1,552] | 1,488× | [1,353, 1,561] | 1 972 / 2 988 | 1,515× [1,515, 1,576] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `fibonacci` | 30 | 24,499 | 73,370 | 2,995× (2,26 / 75,13 / 75,46) | [2,945, 3,043] | [2,920, 3,062] | 2,410× | [0,980, 2,974] | 1 972 / 2 988 | 1,515× [1,514, 1,580] | confirmed_regression / inconclusive | confirmed_regression / confirmed_regression |
| `arithmetic-loop` | 30 | 311,028 | 527,090 | 1,695× (25,26 / 584,13 / 649,35) | [1,678, 1,748] | [1,671, 1,769] | 1,688× | [1,666, 1,716] | 1 972 / 2 988 | 1,515× [1,513, 1,543] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `string-build` | 30 | 1917,306 | 9,475 | 0,005× (0,50 / 34,34 / 35,67) | [0,005, 0,005] | [0,005, 0,005] | 0,005× | [0,005, 0,006] | 67 380 / 6 824 | 0,101× [0,099, 0,101] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 506,115 | 307,794 | 0,608× (19,21 / 351,78 / 1510,59) | [0,586, 0,618] | [0,574, 0,625] | 0,603× | [0,598, 0,609] | 26 160 / 10 796 | 0,413× [0,408, 0,414] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 78,133 | 124,538 | 1,594× (19,48 / 149,57 / 150,29) | [1,552, 1,676] | [1,536, 1,935] | 1,647× | [1,547, 2,357] | 33 290 / 20 908 | 0,628× [0,626, 0,631] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 21,995 | 76,443 | 3,476× (2,03 / 79,66 / 84,17) | [3,411, 3,578] | [3,390, 3,606] | 1,828× | [1,099, 3,522] | 2 100 / 3 372 | 1,606× [1,602, 1,609] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `app-bundle` | 30 | 1,170 | 2,357 | 2,015× (0,38 / 17,44 / 31,38) | [1,906, 2,223] | [1,850, 2,335] | 1,970× | [1,925, 2,198] | 2 228 / 3 498 | 1,570× [1,545, 1,654] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `richards` | 30 | 315,976 | 1077,682 | 3,411× (12,06 / 1095,60 / 1097,91) | [3,392, 3,430] | [3,383, 3,439] | 3,395× | [3,262, 3,417] | 2 866 / 3 244 | 1,132× [1,130, 1,170] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `deltablue` | 30 | 601,230 | 1560,042 | 2,595× (22,42 / 1589,45 / 1597,55) | [2,570, 2,611] | [2,559, 2,618] | 2,587× | [2,552, 2,615] | 52 180 / 4 384 | 0,084× [0,082, 0,084] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Host mínimo `mh-core` vs. `qjs-bcrun` (`bytecode`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 1,125 | 1,621 | 1,440× (0,25 / 2,49 / 28,53) | [1,407, 1,490] | [1,389, 1,518] | 1,422× | [1,384, 1,458] | 3 278 / 3 578 | 1,092× [1,075, 1,112] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `fibonacci` | 30 | 29,890 | 79,377 | 2,656× (3,30 / 82,10 / 83,61) | [1,435, 2,711] | [1,386, 2,738] | 1,837× | [1,021, 2,687] | 3 256 / 3 560 | 1,093× [1,052, 1,110] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `arithmetic-loop` | 30 | 293,301 | 613,913 | 2,093× (43,35 / 690,17 / 3428,90) | [2,077, 2,187] | [2,065, 2,208] | 2,103× | [2,083, 2,126] | 3 224 / 3 432 | 1,065× [1,043, 1,093] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `string-build` | 30 | 8,626 | 12,848 | 1,489× (1,54 / 39,40 / 41,58) | [1,393, 1,557] | [1,347, 1,598] | 1,476× | [1,413, 1,789] | 3 726 / 7 272 | 1,952× [1,915, 1,989] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `array-ops` | 30 | 407,714 | 340,991 | 0,836× (25,45 / 367,62 / 372,90) | [0,809, 0,871] | [0,807, 0,875] | 0,836× | [0,779, 0,875] | 26 662 / 11 230 | 0,421× [0,418, 0,423] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 125,391 | 109,755 | 0,875× (9,57 / 136,91 / 172,82) | [0,853, 0,901] | [0,840, 0,925] | 0,844× | [0,730, 0,899] | 33 266 / 21 480 | 0,646× [0,644, 0,650] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 28,256 | 87,894 | 3,111× (2,33 / 92,08 / 92,39) | [1,709, 3,162] | [1,662, 3,177] | 3,128× | [1,663, 3,193] | 3 522 / 3 816 | 1,083× [1,067, 1,110] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `app-bundle` | 30 | 1,834 | 2,900 | 1,581× (0,51 / 3,52 / 23,10) | [1,462, 1,699] | [1,430, 1,757] | 1,577× | [1,509, 1,676] | 3 612 / 4 082 | 1,130× [1,098, 1,149] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `richards` | 30 | 560,713 | 760,628 | 1,357× (27,03 / 791,33 / 805,30) | [1,328, 1,410] | [1,310, 1,414] | 1,349× | [1,305, 1,414] | 3 334 / 3 816 | 1,145× [1,137, 1,195] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |
| `deltablue` | 30 | 1041,581 | 1291,023 | 1,239× (11,50 / 1315,12 / 1362,68) | [1,213, 1,248] | [1,210, 1,253] | 1,229× | [1,210, 1,246] | 3 576 / 4 968 | 1,389× [1,375, 1,445] | confirmed_regression / confirmed_regression | confirmed_regression / confirmed_regression |

#### Host mínimo `mh-full` vs. Static Hermes (`bytecode`)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 3,426 | 1,554 | 0,454× (0,23 / 2,18 / 32,12) | [0,429, 0,467] | [0,422, 0,472] | 0,456× | [0,432, 0,477] | 9 696 / 3 564 | 0,368× [0,363, 0,370] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 46,383 | 74,561 | 1,607× (25,75 / 79,99 / 80,16) | [1,115, 3,342] | [1,095, 3,374] | 3,322× | [1,420, 3,482] | 9 714 / 3 564 | 0,367× [0,358, 0,369] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 483,019 | 620,298 | 1,284× (20,07 / 650,63 / 651,42) | [1,275, 1,295] | [1,273, 1,325] | 1,286× | [1,277, 1,392] | 9 654 / 3 438 | 0,356× [0,351, 0,368] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 8,841 | 10,457 | 1,183× (0,62 / 25,31 / 37,55) | [1,150, 1,240] | [1,118, 1,268] | 1,227× | [1,088, 1,311] | 12 260 / 7 270 | 0,593× [0,580, 0,604] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 871,197 | 323,383 | 0,371× (25,21 / 350,35 / 359,08) | [0,369, 0,389] | [0,367, 0,407] | 0,371× | [0,368, 0,395] | 18 728 / 11 364 | 0,607× [0,598, 0,615] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 66,291 | 112,352 | 1,695× (1,90 / 138,42 / 140,71) | [1,667, 2,624] | [1,647, 2,667] | 1,696× | [1,652, 2,689] | 32 252 / 21 608 | 0,670× [0,664, 0,673] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 28,752 | 83,940 | 2,919× (3,84 / 86,85 / 88,15) | [1,573, 2,997] | [1,511, 3,010] | 2,910× | [2,050, 2,961] | 9 788 / 3 948 | 0,403× [0,395, 0,419] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 3,774 | 2,855 | 0,757× (0,35 / 3,52 / 4,08) | [0,729, 0,820] | [0,717, 0,856] | 0,795× | [0,741, 0,899] | 9 604 / 4 204 | 0,438× [0,428, 0,439] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 219,976 | 798,315 | 3,629× (8,83 / 819,22 / 832,08) | [3,587, 3,645] | [3,328, 3,655] | 3,632× | [3,307, 3,677] | 9 940 / 3 924 | 0,395× [0,385, 0,401] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 461,470 | 1287,214 | 2,789× (12,49 / 1316,88 / 1349,69) | [2,777, 2,908] | [2,769, 2,926] | 2,801× | [2,756, 2,937] | 14 078 / 5 034 | 0,358× [0,350, 0,365] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Full T1 vs. JavaScriptCore JIT (`source`, AG6)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 7,870 | 1,820 | 0,231× (0,34 / 2,62 / 29,50) | [0,225, 0,241] | [0,222, 0,248] | 0,233× | [0,224, 0,242] | 23 948 / 4 970 | 0,208× [0,207, 0,209] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 12,188 | 80,893 | 6,637× (4,42 / 86,31 / 88,58) | [6,416, 6,808] | [6,291, 6,916] | 6,667× | [4,105, 6,928] | 30 014 / 5 012 | 0,167× [0,165, 0,169] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 36,652 | 622,321 | 16,979× (20,30 / 652,04 / 746,17) | [12,438, 25,938] | [12,233, 26,195] | 24,507× | [12,222, 25,972] | 29 936 / 5 096 | 0,170× [0,168, 0,171] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 13,371 | 11,385 | 0,851× (1,28 / 51,07 / 51,63) | [0,806, 0,916] | [0,786, 0,961] | 0,861× | [0,794, 0,951] | 32 338 / 8 874 | 0,274× [0,272, 0,277] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 126,144 | 349,364 | 2,770× (26,21 / 355,55 / 357,85) | [2,606, 2,817] | [2,576, 2,831] | 2,606× | [2,371, 2,801] | 53 830 / 12 974 | 0,241× [0,238, 0,243] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 51,581 | 122,310 | 2,371× (18,35 / 155,17 / 163,48) | [2,102, 4,964] | [1,987, 5,551] | 5,122× | [2,254, 5,869] | 48 712 / 23 184 | 0,476× [0,473, 0,478] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 13,026 | 87,575 | 6,723× (5,31 / 93,45 / 94,61) | [6,159, 7,017] | [5,936, 7,113] | 6,676× | [6,278, 7,033] | 31 536 / 5 580 | 0,177× [0,176, 0,179] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 16,357 | 8,983 | 0,549× (0,94 / 35,41 / 37,20) | [0,528, 0,563] | [0,519, 0,578] | 0,537× | [0,501, 0,575] | 27 434 / 8 864 | 0,323× [0,319, 0,326] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 87,693 | 805,113 | 9,181× (36,95 / 873,11 / 892,85) | [8,727, 11,731] | [8,568, 12,908] | 11,375× | [8,818, 14,227] | 39 662 / 5 886 | 0,148× [0,146, 0,149] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 168,262 | 1311,814 | 7,796× (37,79 / 1392,73 / 1410,32) | [7,353, 8,244] | [7,053, 8,651] | 7,210× | [6,826, 8,061] | 52 190 / 6 764 | 0,130× [0,128, 0,130] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Full T1 vs. JavaScriptCore `--jitless` (`source`, AG6)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 7,232 | 1,772 | 0,245× (0,24 / 2,62 / 29,19) | [0,236, 0,250] | [0,231, 0,253] | 0,243× | [0,236, 0,255] | 22 532 / 4 964 | 0,220× [0,219, 0,222] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 66,483 | 77,402 | 1,164× (20,61 / 80,80 / 82,28) | [1,106, 1,742] | [0,952, 1,836] | 1,115× | [1,050, 1,691] | 22 556 / 5 004 | 0,222× [0,219, 0,223] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 417,471 | 633,122 | 1,517× (31,11 / 662,48 / 667,75) | [1,475, 1,544] | [1,461, 1,566] | 1,507× | [1,460, 1,547] | 22 396 / 5 056 | 0,226× [0,223, 0,228] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 15,036 | 11,041 | 0,734× (1,69 / 44,12 / 45,90) | [0,703, 0,784] | [0,363, 0,823] | 0,694× | [0,249, 0,765] | 26 258 / 8 852 | 0,337× [0,334, 0,342] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 245,016 | 334,732 | 1,366× (26,44 / 360,29 / 363,57) | [1,251, 1,469] | [1,240, 1,476] | 1,250× | [1,227, 1,463] | 35 514 / 12 930 | 0,364× [0,361, 0,367] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 72,159 | 120,855 | 1,675× (30,08 / 149,06 / 152,46) | [1,492, 2,650] | [1,403, 2,741] | 1,479× | [1,430, 1,527] | 36 800 / 23 206 | 0,631× [0,627, 0,633] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 70,542 | 84,334 | 1,196× (3,29 / 87,50 / 89,25) | [1,160, 1,743] | [1,148, 1,783] | 1,209× | [1,139, 1,791] | 23 002 / 5 612 | 0,244× [0,242, 0,247] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 16,344 | 8,880 | 0,543× (1,23 / 35,89 / 36,77) | [0,531, 0,568] | [0,522, 0,603] | 0,543× | [0,512, 0,587] | 25 482 / 8 822 | 0,346× [0,344, 0,348] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 311,395 | 794,625 | 2,552× (39,59 / 862,65 / 888,52) | [2,525, 2,580] | [2,518, 2,652] | 2,554× | [2,503, 2,648] | 23 910 / 5 892 | 0,246× [0,244, 0,248] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 825,469 | 1291,807 | 1,565× (47,45 / 1344,75 / 1360,01) | [1,529, 1,587] | [1,520, 1,613] | 1,540× | [1,512, 1,572] | 32 562 / 6 780 | 0,208× [0,206, 0,210] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Full T1 vs. V8-Node JIT (`source`, AG6, incluye arranque Node)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 22,883 | 1,844 | 0,081× (0,23 / 2,59 / 33,10) | [0,077, 0,083] | [0,075, 0,084] | 0,084× | [0,078, 0,089] | 48 128 / 4 970 | 0,103× [0,103, 0,104] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 25,861 | 80,417 | 3,110× (4,01 / 85,45 / 90,05) | [2,058, 3,248] | [1,538, 3,303] | 3,031× | [1,259, 3,264] | 52 940 / 5 030 | 0,095× [0,094, 0,096] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 60,109 | 627,359 | 10,437× (16,22 / 661,59 / 663,90) | [10,211, 17,600] | [10,139, 18,504] | 17,433× | [10,141, 19,397] | 53 082 / 5 080 | 0,096× [0,095, 0,097] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 36,806 | 11,066 | 0,301× (1,25 / 44,01 / 47,12) | [0,175, 0,328] | [0,168, 0,342] | 0,181× | [0,172, 0,324] | 60 398 / 8 960 | 0,148× [0,146, 0,151] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 102,548 | 333,559 | 3,253× (27,34 / 360,65 / 362,47) | [3,191, 3,457] | [3,168, 3,503] | 3,239× | [3,161, 3,516] | 74 988 / 12 950 | 0,173× [0,172, 0,174] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 83,220 | 119,494 | 1,436× (13,43 / 155,31 / 157,42) | [1,303, 1,537] | [1,264, 1,579] | 1,521× | [1,408, 1,609] | 79 120 / 23 208 | 0,293× [0,291, 0,295] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 25,377 | 86,974 | 3,427× (4,07 / 92,72 / 96,17) | [2,156, 3,532] | [1,606, 3,585] | 3,391× | [1,623, 3,614] | 53 012 / 5 646 | 0,107× [0,104, 0,107] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 28,342 | 8,802 | 0,311× (0,64 / 39,47 / 40,03) | [0,160, 0,325] | [0,157, 0,334] | 0,323× | [0,154, 0,354] | 49 242 / 8 792 | 0,179× [0,177, 0,180] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 69,957 | 804,757 | 11,504× (22,04 / 836,31 / 843,14) | [10,172, 12,835] | [9,831, 13,335] | 11,805× | [9,800, 13,197] | 56 526 / 5 880 | 0,104× [0,103, 0,105] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 106,717 | 1309,380 | 12,270× (33,21 / 1384,39 / 1423,75) | [9,500, 13,882] | [8,937, 14,026] | 12,404× | [9,025, 13,301] | 66 162 / 6 802 | 0,103× [0,101, 0,104] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

#### Full T1 vs. V8-Node `--jitless` (`source`, AG6, incluye arranque Node)

| Carga | n | Base S1 (ms) | Cand S1 (ms) | Cociente S1 (IQR / p95 / p99*) | IC 95 % S1 | IC Bonf S1 | Cociente S2 | IC Bonf S2 | RSS Base/Cand S1 (KiB) | RSS coc. S1 (IC Bonf) | Vered. T S1/S2 | Vered. RSS S1/S2 |
|---|---:|---:|---:|---|---|---|---|---|---|---|---:|---:|
| `startup` | 100 | 24,943 | 1,817 | 0,073× (0,22 / 2,33 / 22,54) | [0,071, 0,075] | [0,070, 0,076] | 0,072× | [0,066, 0,076] | 44 432 / 4 972 | 0,112× [0,111, 0,113] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `fibonacci` | 30 | 72,751 | 77,242 | 1,062× (15,32 / 79,20 / 80,00) | [1,012, 1,243] | [0,899, 1,474] | 1,053× | [0,720, 1,507] | 44 446 / 5 002 | 0,113× [0,111, 0,113] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `arithmetic-loop` | 30 | 225,876 | 620,529 | 2,747× (26,80 / 661,74 / 668,49) | [2,687, 2,822] | [2,536, 2,858] | 2,832× | [2,750, 2,923] | 44 528 / 5 070 | 0,114× [0,113, 0,115] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `string-build` | 30 | 37,114 | 11,246 | 0,303× (1,53 / 38,15 / 38,59) | [0,188, 0,363] | [0,183, 0,374] | 0,235× | [0,177, 0,348] | 51 746 / 8 926 | 0,172× [0,170, 0,175] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `array-ops` | 30 | 131,436 | 328,710 | 2,501× (24,72 / 355,78 / 356,60) | [2,129, 2,605] | [2,105, 2,691] | 2,145× | [2,091, 2,672] | 65 926 / 12 976 | 0,197× [0,196, 0,198] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `object-shapes` | 30 | 93,210 | 117,372 | 1,259× (8,83 / 142,88 / 152,46) | [1,215, 1,325] | [1,199, 1,357] | 1,260× | [1,169, 1,345] | 67 308 / 23 216 | 0,345× [0,343, 0,348] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `closures` | 30 | 67,333 | 83,113 | 1,234× (4,72 / 87,30 / 88,80) | [1,173, 1,778] | [1,157, 1,825] | 1,195× | [0,985, 1,748] | 44 640 / 5 616 | 0,126× [0,126, 0,127] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `app-bundle` | 30 | 30,260 | 8,782 | 0,290× (0,47 / 32,86 / 33,38) | [0,169, 0,306] | [0,167, 0,314] | 0,281× | [0,167, 0,307] | 45 648 / 8 854 | 0,194× [0,193, 0,196] | confirmed_simultaneous / confirmed_simultaneous | confirmed_simultaneous / confirmed_simultaneous |
| `richards` | 30 | 290,532 | 791,974 | 2,726× (36,72 / 848,91 / 858,77) | [2,701, 2,758] | [2,693, 2,829] | 2,741× | [2,713, 2,854] | 44 950 / 5 868 | 0,131× [0,129, 0,132] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |
| `deltablue` | 30 | 492,023 | 1290,346 | 2,623× (31,21 / 1347,10 / 1359,42) | [2,603, 2,645] | [2,599, 2,683] | 2,621× | [2,605, 2,640] | 46 984 / 6 780 | 0,144× [0,143, 0,145] | confirmed_regression / confirmed_regression | confirmed_simultaneous / confirmed_simultaneous |

### 4.4 Tabla recalculada «Cuánto hay que recortar» (línea base AG)

Peor cociente de medianas entre S1 y S2 en la suite `base`. El recorte porcentual es `máx(0, 1 − meta / cociente)`; los ms y KiB absolutos asumen rival fijo sin considerar incertidumbre.

| Pareja | Carga | Peor cociente T (S1/S2) | Meta T | Recorte T (%) | Recorte T (ms) | Peor cociente RSS | Meta RSS | Recorte RSS (%) | Recorte RSS (KiB) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Nano / MicroQuickJS (bc) | `startup` | 1,520× | 0,85× | 44,1 % | 0,484 | 1,515× | 0,90× | 40,6 % | 1 213 |
| Nano / MicroQuickJS (bc) | `fibonacci` | 1,590× | 0,95× | 40,2 % | 24,160 | 1,548× | 0,90× | 41,8 % | 1 277 |
| Nano / MicroQuickJS (bc) | `arithmetic-loop` | 1,664× | 0,95× | 42,9 % | 221,221 | 1,515× | 0,90× | 40,6 % | 1 213 |
| Nano / MicroQuickJS (bc) | `string-build` | 0,007× | 0,95× | Conservar | 0,000 | 0,101× | 0,90× | Conservar | 0 |
| Nano / MicroQuickJS (bc) | `array-ops` | 0,607× | 0,95× | Conservar | 0,000 | 0,414× | 0,90× | Conservar | 0 |
| Nano / MicroQuickJS (bc) | `object-shapes` | 2,110× | 0,95× | 55,0 % | 69,326 | 0,629× | 0,90× | Conservar | 0 |
| Nano / MicroQuickJS (bc) | `closures` | 3,468× | 0,95× | 72,6 % | 55,950 | 1,606× | 0,90× | 44,0 % | 1 482 |
| Nano / MicroQuickJS (bc) | `app-bundle` | 1,938× | 0,95× | 51,0 % | 1,164 | 1,572× | 0,90× | 42,8 % | 1 497 |
| Nano / MicroQuickJS (bc) | `richards` | 3,246× | 0,95× | 70,7 % | 728,121 | 1,132× | 0,90× | 20,5 % | 665 |
| Nano / MicroQuickJS (bc) | `deltablue` | 2,529× | 0,95× | 62,4 % | 951,694 | 0,082× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `startup` | 0,037× | 0,85× | Conservar | 0,000 | 0,057× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `fibonacci` | 0,327× | 0,95× | Conservar | 0,000 | 0,057× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `arithmetic-loop` | 0,054× | 0,95× | Conservar | 0,000 | 0,057× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `string-build` | 0,003× | 0,95× | Conservar | 0,000 | 0,098× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `array-ops` | 0,158× | 0,95× | Conservar | 0,000 | 0,155× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `object-shapes` | 0,217× | 0,95× | Conservar | 0,000 | 0,396× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `closures` | 0,113× | 0,95× | Conservar | 0,000 | 0,064× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `app-bundle` | 0,079× | 0,95× | Conservar | 0,000 | 0,066× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `richards` | 0,859× | 0,95× | Conservar | 0,000 | 0,061× | 0,90× | Conservar | 0 |
| Nano / Moddable XS (.xsb) | `deltablue` | 1,034× | 0,95× | 8,1 % | 124,665 | 0,083× | 0,90× | Conservar | 0 |
| Nano / JerryScript (.snap) | `startup` | 1,401× | 0,85× | 39,3 % | 0,442 | 1,130× | 0,90× | 20,4 % | 608 |
| Nano / JerryScript (.snap) | `fibonacci` | 0,934× | 0,95× | Conservar | 0,000 | 1,161× | 0,90× | 22,5 % | 671 |
| Nano / JerryScript (.snap) | `arithmetic-loop` | 0,527× | 0,95× | Conservar | 0,000 | 1,142× | 0,90× | 21,2 % | 634 |
| Nano / JerryScript (.snap) | `string-build` | 0,043× | 0,95× | Conservar | 0,000 | 2,145× | 0,90× | 58,0 % | 3 925 |
| Nano / JerryScript (.snap) | `array-ops` | 0,629× | 0,95× | Conservar | 0,000 | 1,035× | 0,90× | 13,0 % | 1 401 |
| Nano / JerryScript (.snap) | `object-shapes` | 0,647× | 0,95× | Conservar | 0,000 | 1,309× | 0,90× | 31,2 % | 6 530 |
| Nano / JerryScript (.snap) | `closures` | 0,471× | 0,95× | Conservar | 0,000 | 1,280× | 0,90× | 29,7 % | 1 001 |
| Nano / JerryScript (.snap) | `app-bundle` | 1,171× | 0,95× | 18,9 % | 0,455 | 1,256× | 0,90× | 28,4 % | 993 |
| Nano / JerryScript (.snap) | `richards` | 0,806× | 0,95× | Conservar | 0,000 | 1,236× | 0,90× | 27,2 % | 882 |
| Nano / JerryScript (.snap) | `deltablue` | 0,709× | 0,95× | Conservar | 0,000 | 1,601× | 0,90× | 43,8 % | 1 869 |
| Core / QuickJS-ng (bc) | `startup` | 1,603× | 0,70× | 56,3 % | 1,214 | 1,337× | 0,90× | 32,7 % | 1 406 |
| Core / QuickJS-ng (bc) | `fibonacci` | 2,713× | 0,95× | 65,0 % | 52,535 | 1,352× | 0,90× | 33,4 % | 1 456 |
| Core / QuickJS-ng (bc) | `arithmetic-loop` | 2,168× | 0,95× | 56,2 % | 368,503 | 1,310× | 0,90× | 31,3 % | 1 322 |
| Core / QuickJS-ng (bc) | `string-build` | 1,477× | 0,95× | 35,7 % | 3,944 | 2,168× | 0,90× | 58,5 % | 4 742 |
| Core / QuickJS-ng (bc) | `array-ops` | 0,848× | 0,95× | Conservar | 0,000 | 0,455× | 0,90× | Conservar | 0 |
| Core / QuickJS-ng (bc) | `object-shapes` | 0,882× | 0,95× | Conservar | 0,000 | 0,675× | 0,90× | Conservar | 0 |
| Core / QuickJS-ng (bc) | `closures` | 3,082× | 0,95× | 69,2 % | 61,648 | 1,387× | 0,90× | 35,1 % | 1 692 |
| Core / QuickJS-ng (bc) | `app-bundle` | 1,734× | 0,95× | 45,2 % | 1,315 | 1,383× | 0,90× | 34,9 % | 1 743 |
| Core / QuickJS-ng (bc) | `richards` | 1,367× | 0,95× | 30,5 % | 230,715 | 1,470× | 0,90× | 38,8 % | 1 868 |
| Core / QuickJS-ng (bc) | `deltablue` | 1,228× | 0,95× | 22,6 % | 307,790 | 1,657× | 0,90× | 45,7 % | 2 726 |
| Core / QuickJS-ng (src) | `startup` | 1,389× | 0,85× | 38,8 % | 0,872 | 1,454× | 0,90× | 38,1 % | 1 919 |
| Core / QuickJS-ng (src) | `fibonacci` | 2,500× | 0,95× | 62,0 % | 50,156 | 1,449× | 0,90× | 37,9 % | 1 900 |
| Core / QuickJS-ng (src) | `arithmetic-loop` | 2,166× | 0,95× | 56,1 % | 365,530 | 1,452× | 0,90× | 38,0 % | 1 920 |
| Core / QuickJS-ng (src) | `string-build` | 1,445× | 0,95× | 34,3 % | 3,936 | 2,352× | 0,90× | 61,7 % | 5 445 |
| Core / QuickJS-ng (src) | `array-ops` | 0,865× | 0,95× | Conservar | 0,000 | 0,480× | 0,90× | Conservar | 0 |
| Core / QuickJS-ng (src) | `object-shapes` | 0,899× | 0,95× | Conservar | 0,000 | 0,695× | 0,90× | Conservar | 0 |
| Core / QuickJS-ng (src) | `closures` | 3,046× | 0,95× | 68,8 % | 61,223 | 1,497× | 0,90× | 39,9 % | 2 213 |
| Core / QuickJS-ng (src) | `app-bundle` | 1,339× | 0,95× | 29,1 % | 3,175 | 2,106× | 0,90× | 57,3 % | 5 003 |
| Core / QuickJS-ng (src) | `richards` | 1,349× | 0,95× | 29,6 % | 232,735 | 1,618× | 0,90× | 44,4 % | 2 577 |
| Core / QuickJS-ng (src) | `deltablue` | 1,224× | 0,95× | 22,4 % | 287,686 | 1,787× | 0,90× | 49,6 % | 3 368 |
| Core / Boa (src) | `startup` | 0,381× | 0,80× | Conservar | 0,000 | 0,312× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `fibonacci` | 0,366× | 0,80× | Conservar | 0,000 | 0,311× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `arithmetic-loop` | 0,061× | 0,80× | Conservar | 0,000 | 0,309× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `string-build` | 0,030× | 0,80× | Conservar | 0,000 | 0,522× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `array-ops` | 0,169× | 0,80× | Conservar | 0,000 | 0,470× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `object-shapes` | 0,161× | 0,80× | Conservar | 0,000 | 0,453× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `closures` | 0,121× | 0,80× | Conservar | 0,000 | 0,324× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `app-bundle` | 0,474× | 0,80× | Conservar | 0,000 | 0,442× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `richards` | 0,357× | 0,80× | Conservar | 0,000 | 0,332× | 0,80× | Conservar | 0 |
| Core / Boa (src) | `deltablue` | 0,279× | 0,80× | Conservar | 0,000 | 0,350× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `startup` | 0,511× | 0,70× | Conservar | 0,000 | 0,449× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `fibonacci` | 3,076× | 0,95× | 69,1 % | 53,115 | 0,454× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `arithmetic-loop` | 1,333× | 0,95× | 28,7 % | 191,984 | 0,445× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `string-build` | 1,271× | 0,95× | 25,2 % | 3,127 | 0,673× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `array-ops` | 0,409× | 0,95× | Conservar | 0,000 | 0,658× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `object-shapes` | 1,671× | 0,95× | 43,2 % | 50,831 | 0,699× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `closures` | 2,762× | 0,95× | 65,6 % | 57,988 | 0,508× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `app-bundle` | 0,815× | 0,95× | Conservar | 0,000 | 0,535× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `richards` | 3,588× | 0,95× | 73,5 % | 611,643 | 0,502× | 0,80× | Conservar | 0 |
| Full / Static Hermes (bc) | `deltablue` | 2,842× | 0,95× | 66,6 % | 915,649 | 0,428× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `startup` | 0,460× | 0,70× | Conservar | 0,000 | 0,420× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `fibonacci` | 3,117× | 0,95× | 69,5 % | 52,970 | 0,421× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `arithmetic-loop` | 1,323× | 0,95× | 28,2 % | 186,602 | 0,424× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `string-build` | 1,217× | 0,95× | 21,9 % | 2,776 | 0,615× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `array-ops` | 0,405× | 0,95× | Conservar | 0,000 | 0,619× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `object-shapes` | 1,667× | 0,95× | 43,0 % | 48,362 | 0,673× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `closures` | 2,811× | 0,95× | 66,2 % | 56,111 | 0,465× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `app-bundle` | 0,242× | 0,95× | Conservar | 0,000 | 0,508× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `richards` | 3,507× | 0,95× | 72,9 % | 574,320 | 0,464× | 0,80× | Conservar | 0 |
| Full / Static Hermes (src) | `deltablue` | 2,741× | 0,95× | 65,3 % | 852,769 | 0,392× | 0,80× | Conservar | 0 |

## 5. AG3 — Calibración, arranque frío (≥ 90 % explicado), fases y multi-instancia

### 5.1 Calibración determinista de la sonda de bytes (umbral ≤ 1,0 %)

Traza `A = 262 144 B`, `B = 524 288 B`, `C = 1 048 576 B` → liberar `B` + GC → `D = 2 097 152 B` → liberar todo + GC. Pico teórico neto: **`3 407 872 B`**.

| Motor / Perfil | Modo | Pico neto medido (B) | Delta teórico (B) | Error relativo | Liberado tras `B` (B) | Retorno tras liberar todo (B) | `corrupt_count` | Estado |
|---|---|---:|---:|---:|---:|---:|---:|---|
| Negu Core | JS `ArrayBuffer` | 3 408 216 | 3 407 872 | **0,0101 %** | 524 392 | 32 | N/A | `PASS` |
| Negu Full | JS `ArrayBuffer` | 3 408 216 | 3 407 872 | **0,0101 %** | 524 392 | 32 | N/A | `PASS` |
| QuickJS-ng | JS `ArrayBuffer` | 3 416 056 | 3 407 872 | **0,2402 %** | 524 296 | 0 | 0 | `PASS` |
| QuickJS-ng (directa) | `JSMallocFunctions` | 3 407 872 | 3 407 872 | **0,0000 %** | — | 0 | 0 | `PASS` |

> Nano comparte exactamente la contabilidad de `negu_runtime::Heap`; no dispone de `ArrayBuffer` por contrato, por lo que hereda la calibración verificada de Core/Full (`0,0101 %`).

### 5.2 Desglose de arranque frío (`--noop` + `--single-shot`, `n = 100` pares AB/BA)

Cada host instrumentado se mide en frío bajo `rss-run` alternando `--noop` (mide `fork/exec`, cargador ELF, fallos de página iniciales y `_exit` del mismo binario exacto) y `--single-shot` (una sola ejecución fría de `startup.nbc` o `startup.qbc` sin `collect_garbage()`, sin `smaps_rollup` y sin bucle de repetición).

| Host instrumentado | Pared total (µs) | `--noop` (µs) | Suma fases (µs) | `main` medido (µs) | Explicado (`noop + fases`) | Residual (µs) | Interno (`fases/main`) | Ref. AG1 S1/S2 (µs) | Puerta ≥ 90 % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `negu-nano` (`298 B`) | 1261,8 | 963,4 | 270,9 | 277,4 | **97,83 %** | 27,4 | 97,67 % | `mh-nano` 1094,9 / 1047,9 | `PASS` |
| `negu-core` (`298 B`) | 1617,5 | 942,6 | 652,9 | 661,5 | **98,64 %** | 22,0 | 98,70 % | `mh-core` 1620,8 / 1558,8 | `PASS` |
| `negu-full` (`298 B`) | 1822,3 | 1068,2 | 762,2 | 767,3 | **100,45 %** | -8,1 | 99,33 % | `mh-full` 1554,0 / 1550,1 | `PASS` |
| `quickjs-ng` (`161 B`) | 1069,7 | 756,3 | 278,6 | 282,3 | **96,75 %** | 34,8 | 98,67 % | `qjs-bcrun` 1125,5 / 1096,2 | `PASS` |

Detalle de fases frías (`median`, µs) y cascada desde `empty-bin`:

| Host | `empty-bin → noop` (µs) | `read_file` | `verify` / `load` | `context_create` | `register_host` | `run` | `poll_jobs` | `destroy` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `negu-nano` | +255,2 | 11,0 | 8,0 | 224,6 | 0,6 | 12,4 | 0,0 | 11,7 |
| `negu-core` | +234,4 | 11,0 | 7,8 | 588,3 | 0,6 | 11,9 | 0,2 | 28,7 |
| `negu-full` | +360,0 | 11,5 | 8,2 | 683,4 | 0,8 | 14,3 | 0,2 | 35,1 |
| `quickjs-ng` | +48,1 | 25,4 | 7,7 | 203,5 | 1,4 | 4,4 | 0,0 | 35,0 |

En `startup`, **`context_create_ns` explica por sí solo la mayor parte de la brecha interna de Negu**: Nano paga `~104–160 µs` en frío y Core/Full `~370–570 µs` en frío, frente a `~60–115 µs` en QuickJS-ng, mientras que el suelo `--noop` de Rust añade `+186 a +312 µs` sobre `qjs-phase-bench`.

### 5.3 Fases cálidas por carga (`phases.jsonl`, mediana de 10 iteraciones)

| Carga | Motor | `compile/enc` (µs) | `verify/load` (µs) | `ctx_create` (µs) | `register` (µs) | `first_resp` (µs) | `steady` (µs) | `destroy` (µs) | `live_create` (B) | `peak` (B) | `live_after_gc` (B) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `startup` | `negu-nano` | 67,2 | 1,5 | 104,5 | 0,3 | 16,6 | 1,3 | 8,9 | 28 035 | 28 171 | 28 171 |
| `startup` | `negu-core` | 75,0 | 1,5 | 372,6 | 0,4 | 19,4 | 2,0 | 23,5 | 71 401 | 71 537 | 71 537 |
| `startup` | `negu-full` | 64,5 | 1,3 | 363,4 | 0,5 | 17,6 | 2,0 | 24,3 | 71 401 | 71 537 | 71 537 |
| `startup` | `qjs-bytecode` | 0,0 | 2,7 | 59,1 | 0,6 | 13,6 | 1,5 | 17,2 | 167 672 | 175 856 | 175 768 |
| `startup` | `qjs-source` | 0,0 | 5,2 | 58,7 | 0,6 | 26,7 | 0,5 | 15,6 | 167 672 | 176 392 | 167 672 |
| `app-bundle` | `negu-nano` | 6205,4 | 281,7 | 108,4 | 0,4 | 421,8 | 388,0 | 45,1 | 28 035 | 272 356 | 272 356 |
| `app-bundle` | `negu-core` | 5699,6 | 289,2 | 384,6 | 0,5 | 475,7 | 448,9 | 60,5 | 71 401 | 315 722 | 248 250 |
| `app-bundle` | `negu-full` | 5828,2 | 374,4 | 375,1 | 0,5 | 617,3 | 475,7 | 63,0 | 71 401 | 315 722 | 248 250 |
| `app-bundle` | `qjs-bytecode` | 0,0 | 139,5 | 61,3 | 0,7 | 499,1 | 190,1 | 104,7 | 167 672 | 510 701 | 510 701 |
| `app-bundle` | `qjs-source` | 0,0 | 2289,7 | 69,4 | 0,9 | 2916,8 | 213,5 | 108,3 | 167 672 | 852 200 | 600 824 |
| `closures` | `negu-nano` | 136,7 | 4,8 | 139,8 | 0,9 | 47427,2 | 68772,3 | 64,4 | 28 035 | 436 554 | 436 554 |
| `closures` | `negu-core` | 130,1 | 3,9 | 442,0 | 0,8 | 58181,2 | 83098,8 | 102,8 | 71 401 | 479 920 | 479 920 |
| `closures` | `negu-full` | 161,9 | 4,3 | 420,4 | 0,8 | 52251,7 | 78560,1 | 101,1 | 71 401 | 479 920 | 479 920 |
| `closures` | `qjs-bytecode` | 0,0 | 2,5 | 75,8 | 1,0 | 26047,9 | 26040,0 | 107,5 | 167 672 | 473 272 | 473 272 |
| `closures` | `qjs-source` | 0,0 | 47,5 | 93,5 | 1,5 | 49735,1 | 73326,3 | 145,2 | 167 672 | 465 224 | 465 224 |
| `richards` | `negu-nano` | 706,6 | 33,1 | 139,6 | 1,1 | 979931,1 | 1008633,4 | 96,8 | 28 035 | 354 611 | 354 611 |
| `richards` | `negu-core` | 817,8 | 37,0 | 456,8 | 1,0 | 734229,4 | 736027,1 | 126,5 | 71 401 | 397 977 | 80 894 |
| `richards` | `negu-full` | 704,3 | 33,7 | 433,9 | 0,9 | 729665,7 | 740029,6 | 137,8 | 71 401 | 397 977 | 80 894 |
| `richards` | `qjs-bytecode` | 0,0 | 21,7 | 95,3 | 1,4 | 529409,1 | 540130,2 | 90,9 | 167 672 | 340 973 | 206 821 |
| `richards` | `qjs-source` | 0,0 | 281,6 | 97,5 | 1,4 | 563018,8 | 588365,5 | 101,5 | 167 672 | 332 126 | 208 297 |
| `deltablue` | `negu-nano` | 1173,5 | 61,9 | 145,8 | 1,1 | 1474814,0 | 1512591,4 | 211,8 | 28 035 | 1 048 589 | 1 007 054 |
| `deltablue` | `negu-core` | 1174,0 | 61,4 | 446,5 | 0,9 | 1251965,1 | 1303472,2 | 175,5 | 71 401 | 1 048 886 | 90 234 |
| `deltablue` | `negu-full` | 1175,9 | 62,4 | 437,7 | 0,9 | 1241873,8 | 1246598,5 | 190,8 | 71 401 | 1 048 886 | 90 234 |
| `deltablue` | `qjs-bytecode` | 0,0 | 34,9 | 92,5 | 1,3 | 1008452,9 | 1014142,6 | 128,1 | 167 672 | 547 360 | 243 864 |
| `deltablue` | `qjs-source` | 0,0 | 452,9 | 92,7 | 1,4 | 1026118,4 | 1063390,5 | 133,6 | 167 672 | 563 360 | 248 604 |
| `string-build` | `negu-nano` | 123,1 | 3,6 | 120,2 | 0,4 | 7715,3 | 5864,2 | 49,5 | 28 035 | 5 027 708 | 5 027 708 |
| `string-build` | `negu-core` | 109,4 | 2,9 | 405,1 | 0,6 | 8490,9 | 6823,0 | 71,6 | 71 401 | 5 071 074 | 271 660 |
| `string-build` | `negu-full` | 104,1 | 3,0 | 377,2 | 0,5 | 8363,2 | 6612,6 | 66,6 | 71 401 | 5 071 074 | 271 660 |
| `string-build` | `qjs-bytecode` | 0,0 | 1,6 | 67,4 | 0,8 | 5997,1 | 6198,0 | 45,9 | 167 672 | 616 563 | 375 801 |
| `string-build` | `qjs-source` | 0,0 | 18,3 | 70,2 | 0,9 | 9109,6 | 8787,4 | 45,2 | 167 672 | 616 355 | 367 705 |
| `dev-rules-batch` | `negu-nano` | 272,9 | 11,3 | 102,0 | 0,3 | 27,1 | 5,7 | 9,6 | 28 035 | 29 644 | 29 644 |
| `dev-rules-batch` | `negu-core` | 274,5 | 11,2 | 432,4 | 0,5 | 23,6 | 10,3 | 34,2 | 71 401 | 73 010 | 73 010 |
| `dev-rules-batch` | `negu-full` | 274,0 | 11,1 | 367,2 | 0,4 | 23,3 | 8,7 | 32,2 | 71 401 | 73 010 | 73 010 |
| `dev-rules-batch` | `qjs-bytecode` | 0,0 | 6,1 | 59,9 | 0,7 | 23,6 | 2,3 | 18,5 | 167 672 | 184 008 | 179 936 |
| `dev-rules-batch` | `qjs-source` | 0,0 | 92,7 | 79,7 | 0,9 | 130,3 | 2,0 | 28,8 | 167 672 | 193 781 | 181 967 |
| `dev-json-batch` | `negu-nano` | 246,6 | 9,8 | 107,8 | 0,3 | 26,6 | 6,0 | 9,9 | 28 035 | 29 643 | 29 643 |
| `dev-json-batch` | `negu-core` | 250,4 | 9,7 | 437,7 | 0,5 | 26,3 | 9,8 | 30,1 | 71 401 | 73 009 | 73 009 |
| `dev-json-batch` | `negu-full` | 242,4 | 10,6 | 469,6 | 0,6 | 24,6 | 11,3 | 31,0 | 71 401 | 73 009 | 73 009 |
| `dev-json-batch` | `qjs-bytecode` | 0,0 | 3,8 | 60,6 | 0,7 | 24,2 | 4,4 | 19,1 | 167 672 | 188 791 | 184 751 |
| `dev-json-batch` | `qjs-source` | 0,0 | 59,3 | 62,6 | 0,7 | 122,4 | 1,5 | 21,4 | 167 672 | 197 926 | 189 818 |
| `dev-plugin-events` | `negu-nano` | 426,6 | 18,8 | 139,8 | 0,4 | 39,5 | 6,0 | 12,6 | 28 035 | 29 435 | 29 435 |
| `dev-plugin-events` | `negu-core` | 279,1 | 12,0 | 383,4 | 0,5 | 24,7 | 8,1 | 28,9 | 71 401 | 72 801 | 72 801 |
| `dev-plugin-events` | `negu-full` | 324,4 | 12,9 | 367,4 | 0,4 | 23,9 | 8,1 | 31,8 | 71 401 | 72 801 | 72 801 |
| `dev-plugin-events` | `qjs-bytecode` | 0,0 | 4,3 | 59,9 | 0,6 | 30,7 | 4,2 | 17,4 | 167 672 | 188 402 | 188 402 |
| `dev-plugin-events` | `qjs-source` | 0,0 | 81,1 | 63,7 | 0,7 | 150,0 | 1,6 | 21,3 | 167 672 | 199 397 | 182 416 |
| `dev-host-bridge` | `negu-nano` | 195,4 | 6,8 | 114,4 | 0,3 | 25,5 | 3,6 | 10,1 | 28 035 | 29 163 | 29 163 |
| `dev-host-bridge` | `negu-core` | 171,3 | 5,3 | 373,6 | 0,4 | 19,8 | 4,6 | 24,0 | 71 401 | 72 529 | 72 529 |
| `dev-host-bridge` | `negu-full` | 164,0 | 5,5 | 366,0 | 0,4 | 21,0 | 4,9 | 24,1 | 71 401 | 72 529 | 72 529 |
| `dev-host-bridge` | `qjs-bytecode` | 0,0 | 2,1 | 59,5 | 0,6 | 25,2 | 4,0 | 18,3 | 167 672 | 183 776 | 179 736 |
| `dev-host-bridge` | `qjs-source` | 0,0 | 34,1 | 63,3 | 0,7 | 86,2 | 1,3 | 20,5 | 167 672 | 183 682 | 179 736 |

### 5.4 Multi-instancia `1 / 10 / 100` (`--two-cycles`, `Private_Dirty` incremental)

Se separan explícitamente las configuraciones con **runtime/heap aislado** (`separate` / `empty`) de las que comparten módulo compilado (`shared`) o runtime (`shared-rt` en QuickJS-ng).

| Programa | Motor / Perfil | Modo | `n` | `Private_Dirty` base (KiB) | Delta GC c1 (KiB) | **KiB/ctx (GC c1)** | Delta GC c2 (KiB) | Imagen comp. (B) | Total c1 (ms) |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|
| `empty` | `negu-nano` | `empty` | 1 | 188 | 124 | **124,00** | 148 | 0 | 0,44 |
| `empty` | `negu-core` | `empty` | 1 | 188 | 312 | **312,00** | 352 | 0 | 0,75 |
| `empty` | `negu-full` | `empty` | 1 | 184 | 312 | **312,00** | 352 | 0 | 0,71 |
| `empty` | `quickjs-ng-default` | `empty` | 1 | 140 | 168 | **168,00** | 172 | 0 | 0,34 |
| `empty` | `negu-nano` | `empty` | 10 | 188 | 1 148 | **114,80** | 1 156 | 0 | 1,73 |
| `empty` | `negu-core` | `empty` | 10 | 184 | 2 644 | **264,40** | 2 868 | 0 | 5,25 |
| `empty` | `negu-full` | `empty` | 10 | 188 | 2 644 | **264,40** | 2 868 | 0 | 5,34 |
| `empty` | `quickjs-ng-default` | `empty` | 10 | 144 | 1 660 | **166,00** | 1 680 | 0 | 1,65 |
| `empty` | `negu-nano` | `empty` | 100 | 188 | 11 256 | **112,56** | 11 392 | 0 | 17,85 |
| `empty` | `negu-core` | `empty` | 100 | 184 | 26 264 | **262,64** | 28 916 | 0 | 59,97 |
| `empty` | `negu-full` | `empty` | 100 | 184 | 26 260 | **262,60** | 28 912 | 0 | 56,09 |
| `empty` | `quickjs-ng-default` | `empty` | 100 | 144 | 16 568 | **165,68** | 16 600 | 0 | 16,61 |
| `dev-rules-batch` | `negu-nano` | `shared` | 1 | 188 | 252 | **252,00** | 276 | 1 785 | 1,04 |
| `dev-rules-batch` | `negu-nano` | `separate` | 1 | 184 | 256 | **256,00** | 284 | 1 785 | 1,34 |
| `dev-rules-batch` | `negu-core` | `shared` | 1 | 188 | 428 | **428,00** | 520 | 1 785 | 1,61 |
| `dev-rules-batch` | `negu-core` | `separate` | 1 | 188 | 428 | **428,00** | 520 | 1 785 | 1,42 |
| `dev-rules-batch` | `negu-full` | `shared` | 1 | 184 | 432 | **432,00** | 524 | 1 785 | 1,36 |
| `dev-rules-batch` | `negu-full` | `separate` | 1 | 188 | 428 | **428,00** | 520 | 1 785 | 2,43 |
| `dev-rules-batch` | `quickjs-ng-default` | `separate` | 1 | 144 | 220 | **220,00** | 224 | 3 796 | 0,55 |
| `dev-rules-batch` | `quickjs-ng-default` | `shared-rt` | 1 | 144 | 216 | **216,00** | 220 | 3 796 | 0,55 |
| `dev-rules-batch` | `negu-nano` | `shared` | 10 | 188 | 1 700 | **170,00** | 1 728 | 1 785 | 8,58 |
| `dev-rules-batch` | `negu-nano` | `separate` | 10 | 188 | 1 740 | **174,00** | 1 772 | 1 785 | 10,04 |
| `dev-rules-batch` | `negu-core` | `shared` | 10 | 184 | 3 284 | **328,40** | 3 336 | 1 785 | 12,20 |
| `dev-rules-batch` | `negu-core` | `separate` | 10 | 184 | 3 340 | **334,00** | 3 396 | 1 785 | 12,37 |
| `dev-rules-batch` | `negu-full` | `shared` | 10 | 184 | 3 284 | **328,40** | 3 336 | 1 785 | 12,39 |
| `dev-rules-batch` | `negu-full` | `separate` | 10 | 188 | 3 336 | **333,60** | 3 392 | 1 785 | 12,09 |
| `dev-rules-batch` | `quickjs-ng-default` | `separate` | 10 | 144 | 1 896 | **189,60** | 1 916 | 3 796 | 5,24 |
| `dev-rules-batch` | `quickjs-ng-default` | `shared-rt` | 10 | 144 | 824 | **82,40** | 844 | 3 796 | 4,69 |
| `dev-rules-batch` | `negu-nano` | `shared` | 100 | 188 | 16 392 | **163,92** | 16 588 | 1 785 | 84,31 |
| `dev-rules-batch` | `negu-nano` | `separate` | 100 | 188 | 16 840 | **168,40** | 17 048 | 1 785 | 82,64 |
| `dev-rules-batch` | `negu-core` | `shared` | 100 | 188 | 32 148 | **321,48** | 34 860 | 1 785 | 121,00 |
| `dev-rules-batch` | `negu-core` | `separate` | 100 | 188 | 32 588 | **325,88** | 36 484 | 1 785 | 116,92 |
| `dev-rules-batch` | `negu-full` | `shared` | 100 | 188 | 32 148 | **321,48** | 34 860 | 1 785 | 143,75 |
| `dev-rules-batch` | `negu-full` | `separate` | 100 | 188 | 32 572 | **325,72** | 36 504 | 1 785 | 142,65 |
| `dev-rules-batch` | `quickjs-ng-default` | `separate` | 100 | 144 | 18 792 | **187,92** | 18 816 | 3 796 | 46,68 |
| `dev-rules-batch` | `quickjs-ng-default` | `shared-rt` | 100 | 140 | 7 052 | **70,52** | 7 076 | 3 796 | 40,86 |
| `dev-json-batch` | `negu-nano` | `shared` | 1 | 184 | 408 | **408,00** | 396 | 1 585 | 1,35 |
| `dev-json-batch` | `negu-nano` | `separate` | 1 | 188 | 412 | **412,00** | 396 | 1 585 | 1,39 |
| `dev-json-batch` | `negu-core` | `shared` | 1 | 184 | 596 | **596,00** | 616 | 1 585 | 2,44 |
| `dev-json-batch` | `negu-core` | `separate` | 1 | 184 | 596 | **596,00** | 624 | 1 585 | 1,97 |
| `dev-json-batch` | `negu-full` | `shared` | 1 | 184 | 596 | **596,00** | 616 | 1 585 | 1,95 |
| `dev-json-batch` | `negu-full` | `separate` | 1 | 188 | 596 | **596,00** | 624 | 1 585 | 2,42 |
| `dev-json-batch` | `quickjs-ng-default` | `separate` | 1 | 144 | 220 | **220,00** | 220 | 2 930 | 0,98 |
| `dev-json-batch` | `quickjs-ng-default` | `shared-rt` | 1 | 144 | 216 | **216,00** | 216 | 2 930 | 0,98 |
| `dev-json-batch` | `negu-nano` | `shared` | 10 | 188 | 3 072 | **307,20** | 3 168 | 1 585 | 11,19 |
| `dev-json-batch` | `negu-nano` | `separate` | 10 | 188 | 3 112 | **311,20** | 3 312 | 1 585 | 11,96 |
| `dev-json-batch` | `negu-core` | `shared` | 10 | 188 | 4 728 | **472,80** | 5 096 | 1 585 | 17,90 |
| `dev-json-batch` | `negu-core` | `separate` | 10 | 184 | 4 776 | **477,60** | 5 124 | 1 585 | 22,97 |
| `dev-json-batch` | `negu-full` | `shared` | 10 | 184 | 4 732 | **473,20** | 5 092 | 1 585 | 17,82 |
| `dev-json-batch` | `negu-full` | `separate` | 10 | 188 | 4 772 | **477,20** | 5 124 | 1 585 | 17,59 |
| `dev-json-batch` | `quickjs-ng-default` | `separate` | 10 | 140 | 1 936 | **193,60** | 1 960 | 2 930 | 8,63 |
| `dev-json-batch` | `quickjs-ng-default` | `shared-rt` | 10 | 144 | 764 | **76,40** | 784 | 2 930 | 8,27 |
| `dev-json-batch` | `negu-nano` | `shared` | 100 | 188 | 29 612 | **296,12** | 31 656 | 1 585 | 116,11 |
| `dev-json-batch` | `negu-nano` | `separate` | 100 | 188 | 30 068 | **300,68** | 32 128 | 1 585 | 131,92 |
| `dev-json-batch` | `negu-core` | `shared` | 100 | 188 | 46 372 | **463,72** | 51 972 | 1 585 | 196,78 |
| `dev-json-batch` | `negu-core` | `separate` | 100 | 188 | 46 848 | **468,48** | 52 364 | 1 585 | 205,15 |
| `dev-json-batch` | `negu-full` | `shared` | 100 | 184 | 46 376 | **463,76** | 51 972 | 1 585 | 231,30 |
| `dev-json-batch` | `negu-full` | `separate` | 100 | 184 | 46 828 | **468,28** | 52 372 | 1 585 | 226,77 |
| `dev-json-batch` | `quickjs-ng-default` | `separate` | 100 | 144 | 19 164 | **191,64** | 19 196 | 2 930 | 116,36 |
| `dev-json-batch` | `quickjs-ng-default` | `shared-rt` | 100 | 144 | 6 344 | **63,44** | 6 376 | 2 930 | 104,28 |
| `dev-plugin-events` | `negu-nano` | `shared` | 1 | 188 | 264 | **264,00** | 300 | 1 740 | 0,72 |
| `dev-plugin-events` | `negu-nano` | `separate` | 1 | 188 | 264 | **264,00** | 304 | 1 740 | 0,74 |
| `dev-plugin-events` | `negu-core` | `shared` | 1 | 184 | 456 | **456,00** | 628 | 1 740 | 1,06 |
| `dev-plugin-events` | `negu-core` | `separate` | 1 | 184 | 456 | **456,00** | 628 | 1 740 | 1,07 |
| `dev-plugin-events` | `negu-full` | `shared` | 1 | 188 | 452 | **452,00** | 624 | 1 740 | 1,23 |
| `dev-plugin-events` | `negu-full` | `separate` | 1 | 188 | 452 | **452,00** | 624 | 1 740 | 1,07 |
| `dev-plugin-events` | `quickjs-ng-default` | `separate` | 1 | 140 | 240 | **240,00** | 240 | 4 297 | 0,45 |
| `dev-plugin-events` | `quickjs-ng-default` | `shared-rt` | 1 | 144 | 240 | **240,00** | 240 | 4 297 | 0,46 |
| `dev-plugin-events` | `negu-nano` | `shared` | 10 | 184 | 1 844 | **184,40** | 1 916 | 1 740 | 5,17 |
| `dev-plugin-events` | `negu-nano` | `separate` | 10 | 184 | 1 880 | **188,00** | 1 944 | 1 740 | 5,35 |
| `dev-plugin-events` | `negu-core` | `shared` | 10 | 184 | 3 492 | **349,20** | 4 116 | 1 740 | 8,30 |
| `dev-plugin-events` | `negu-core` | `separate` | 10 | 188 | 3 528 | **352,80** | 3 552 | 1 740 | 8,61 |
| `dev-plugin-events` | `negu-full` | `shared` | 10 | 188 | 3 492 | **349,20** | 4 104 | 1 740 | 8,68 |
| `dev-plugin-events` | `negu-full` | `separate` | 10 | 184 | 3 524 | **352,40** | 3 548 | 1 740 | 8,80 |
| `dev-plugin-events` | `quickjs-ng-default` | `separate` | 10 | 140 | 2 040 | **204,00** | 2 064 | 4 297 | 3,41 |
| `dev-plugin-events` | `quickjs-ng-default` | `shared-rt` | 10 | 140 | 912 | **91,20** | 936 | 4 297 | 3,01 |
| `dev-plugin-events` | `negu-nano` | `shared` | 100 | 184 | 17 648 | **176,48** | 19 128 | 1 740 | 51,19 |
| `dev-plugin-events` | `negu-nano` | `separate` | 100 | 184 | 18 044 | **180,44** | 19 496 | 1 740 | 53,47 |
| `dev-plugin-events` | `negu-core` | `shared` | 100 | 188 | 34 156 | **341,56** | 37 108 | 1 740 | 86,67 |
| `dev-plugin-events` | `negu-core` | `separate` | 100 | 184 | 34 580 | **345,80** | 37 404 | 1 740 | 114,47 |
| `dev-plugin-events` | `negu-full` | `shared` | 100 | 184 | 34 172 | **341,72** | 37 344 | 1 740 | 84,22 |
| `dev-plugin-events` | `negu-full` | `separate` | 100 | 188 | 34 580 | **345,80** | 37 596 | 1 740 | 88,54 |
| `dev-plugin-events` | `quickjs-ng-default` | `separate` | 100 | 144 | 20 056 | **200,56** | 20 100 | 4 297 | 35,33 |
| `dev-plugin-events` | `quickjs-ng-default` | `shared-rt` | 100 | 140 | 7 844 | **78,44** | 7 884 | 4 297 | 28,52 |
| `dev-host-bridge` | `negu-nano` | `shared` | 1 | 188 | 172 | **172,00** | 192 | 888 | 0,75 |
| `dev-host-bridge` | `negu-nano` | `separate` | 1 | 188 | 180 | **180,00** | 200 | 888 | 0,76 |
| `dev-host-bridge` | `negu-core` | `shared` | 1 | 188 | 340 | **340,00** | 340 | 888 | 1,08 |
| `dev-host-bridge` | `negu-core` | `separate` | 1 | 188 | 340 | **340,00** | 344 | 888 | 1,07 |
| `dev-host-bridge` | `negu-full` | `shared` | 1 | 188 | 340 | **340,00** | 340 | 888 | 1,05 |
| `dev-host-bridge` | `negu-full` | `separate` | 1 | 184 | 344 | **344,00** | 348 | 888 | 1,06 |
| `dev-host-bridge` | `quickjs-ng-default` | `separate` | 1 | 144 | 200 | **200,00** | 200 | 1 431 | 0,39 |
| `dev-host-bridge` | `quickjs-ng-default` | `shared-rt` | 1 | 140 | 204 | **204,00** | 204 | 1 431 | 0,38 |
| `dev-host-bridge` | `negu-nano` | `shared` | 10 | 188 | 1 256 | **125,60** | 1 268 | 888 | 5,37 |
| `dev-host-bridge` | `negu-nano` | `separate` | 10 | 184 | 1 284 | **128,40** | 1 292 | 888 | 4,81 |
| `dev-host-bridge` | `negu-core` | `shared` | 10 | 184 | 2 836 | **283,60** | 2 972 | 888 | 9,19 |
| `dev-host-bridge` | `negu-core` | `separate` | 10 | 184 | 2 868 | **286,80** | 2 992 | 888 | 9,17 |
| `dev-host-bridge` | `negu-full` | `shared` | 10 | 188 | 2 840 | **284,00** | 2 964 | 888 | 8,12 |
| `dev-host-bridge` | `negu-full` | `separate` | 10 | 188 | 2 860 | **286,00** | 2 992 | 888 | 8,21 |
| `dev-host-bridge` | `quickjs-ng-default` | `separate` | 10 | 140 | 1 796 | **179,60** | 1 816 | 1 431 | 2,94 |
| `dev-host-bridge` | `quickjs-ng-default` | `shared-rt` | 10 | 144 | 724 | **72,40** | 744 | 1 431 | 2,33 |
| `dev-host-bridge` | `negu-nano` | `shared` | 100 | 188 | 12 112 | **121,12** | 12 156 | 888 | 45,81 |
| `dev-host-bridge` | `negu-nano` | `separate` | 100 | 184 | 12 336 | **123,36** | 12 376 | 888 | 48,58 |
| `dev-host-bridge` | `negu-core` | `shared` | 100 | 188 | 27 836 | **278,36** | 30 568 | 888 | 87,73 |
| `dev-host-bridge` | `negu-core` | `separate` | 100 | 188 | 28 068 | **280,68** | 30 752 | 888 | 112,72 |
| `dev-host-bridge` | `negu-full` | `shared` | 100 | 184 | 27 856 | **278,56** | 30 572 | 888 | 86,98 |
| `dev-host-bridge` | `negu-full` | `separate` | 100 | 188 | 28 068 | **280,68** | 30 740 | 888 | 104,84 |
| `dev-host-bridge` | `quickjs-ng-default` | `separate` | 100 | 140 | 17 776 | **177,76** | 17 808 | 1 431 | 31,05 |
| `dev-host-bridge` | `quickjs-ng-default` | `shared-rt` | 100 | 144 | 6 076 | **60,76** | 6 108 | 1 431 | 24,67 |

### 5.5 Métricas ausentes / pendientes con causa técnica

| Motor | Métrica ausente | Estado | Causa técnica |
|---|---|---|---|
| MicroQuickJS | Heap separado, fases internas, multi-instancia | `pendiente` | El CLI `mqjs` mezcla parser, arena fija y runtime en una sola imagen sin API pública de contabilización ni multi-instancia aislada comparable. |
| Moddable XS | Heap separado, fases internas, multi-instancia | `pendiente` | El cargador `xs-bcrun` ejecuta sobre `xsMachine` con slots/chunks propios; no separa heap gestionado de tablas del runtime en una sonda calibrada. |
| JerryScript | Heap separado, fases internas, multi-instancia | `pendiente` | `jerry_heap_stats` mide arena fija compilada; falta adaptador equivalente de fases y multi-instancia sobre `JERRY_GLOBAL_HEAP_SIZE`. |
| Boa | Heap separado, fases internas, multi-instancia | `pendiente` | `boa` CLI no expone contador de asignaciones de heap ni modo multi-instancia sin modificar el motor externo. |
| Static Hermes | Heap separado, fases internas, multi-instancia | `pendiente` | Solo se dispone de binarios `prebuilt` (`hermes`/`hermesc`) sin cabeceras ni biblioteca estática para inyectar sonda de heap y crear N runtimes. |
| JavaScriptCore | Heap separado, fases internas, multi-instancia | `pendiente` | `libjavascriptcoregtk-4.1` no ofrece hook C público de asignaciones exactas comparable a `JSMallocFunctions` (GC propietario con bmalloc). |
| V8 (vía Node.js) | Heap aislado sin Node, multi-instancia | `pendiente` | Node.js agrega heap del runtime/event loop y no equivale a un `v8::Isolate` limpio; se requiere `d8` o embedder C++ propio. |
| V8 (`d8` aislado) | Todas las series | `sin evidencia` | Ausente en el entorno local. |
| SpiderMonkey | Todas las series | `sin evidencia` | `libmozjs-140-0` carece de shell `js` y cabeceras `-dev`. |

## 6. AG4 — Programas persistentes (4 de desarrollo + 3 controles)

Arnés simétrico sin E/S en la ruta caliente (`hostChecksum(a,b)` y `hostTransform(tag,val,w)`). `30` pares AB/BA independientes por sesión (`S1 = 0x4e45475541470401`, `S2 = 0x4e45475541470402`), `m = 80` contrastes Bonferroni (`80 000` remuestreos por contraste, IC simultáneo **`99,938 %`**). Base: QuickJS-ng (`qjs-persistent-bench`).

| Archivo | Rol | Dominio | Calent. / Lotes / Unid. | Nano | Oráculo |
|---|---|---|---|---|---|
| `dev-rules-batch.js` | dev | rules | 2 / 20 / 250 | `ok` | `1:355552` |
| `dev-json-batch.js` | dev | json | 2 / 20 / 60 | `ok` | `1:42900332` |
| `dev-plugin-events.js` | dev | plugins | 2 / 20 / 400 | `ok` | `1:18993931` |
| `dev-host-bridge.js` | dev | host_bridge | 2 / 20 / 2500 | `ok` | `1:71752968` |
| `ctrl-promises-batch.js` | control | promises | 2 / 20 / 200 | `rejected_rc_1` | `1:942800` |
| `ctrl-reactivity-batch.js` | control | reactivity | 2 / 20 / 200 | `ok` | `1:4461408` |
| `ctrl-deltablue-reuse.js` | control | solver | 1 / 5 / 10 | `ok` | `1:1560` |

### Resultados emparejados S1 y S2 (`negu-lab analyze-pairs`)

| Serie | Métrica (dir. / meta) | Base S1 | Cand S1 | Cociente S1 (IC Bonf) | Cociente S2 (IC Bonf) | Vered. S1 / S2 |
|---|---|---:|---:|---|---|---|
| `nano_dev-rules-batch` | `first_response` (`lower`, 0,85×) | 319,4 µs | 768,0 µs | 2,404× [1,908, 2,827] | 2,133× [1,797, 2,467] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-rules-batch` | `throughput` (`higher`, 1,15×) | 947562 op/s | 438848 op/s | 0,463× [0,452, 0,471] | 0,464× [0,437, 0,475] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-rules-batch` | `heap` (`lower`, 0,85×) | 190,1 KiB | 551,2 KiB | 2,900× [2,900, 2,900] | 2,900× [2,900, 2,900] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-rules-batch` | `rss` (`lower`, 0,90×) | 3 724 KiB | 5 702 KiB | 1,531× [1,517, 1,565] | 1,542× [1,523, 1,563] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-rules-batch` | `first_response` (`lower`, 0,85×) | 316,6 µs | 637,5 µs | 2,013× [1,663, 2,434] | 1,891× [1,725, 2,166] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-rules-batch` | `throughput` (`higher`, 1,20×) | 938725 op/s | 456171 op/s | 0,486× [0,467, 0,504] | 0,495× [0,477, 0,502] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-rules-batch` | `heap` (`lower`, 0,70×) | 190,1 KiB | 593,6 KiB | 3,122× [3,122, 3,122] | 3,122× [3,122, 3,122] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-rules-batch` | `rss` (`lower`, 0,90×) | 3 724 KiB | 6 012 KiB | 1,614× [1,604, 1,642] | 1,624× [1,611, 1,647] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-rules-batch` | `first_response` (`lower`, 0,85×) | 309,2 µs | 647,7 µs | 2,095× [1,607, 2,406] | 2,030× [1,756, 2,453] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-rules-batch` | `throughput` (`higher`, 1,15×) | 958889 op/s | 473099 op/s | 0,493× [0,459, 0,506] | 0,501× [0,467, 0,515] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-rules-batch` | `heap` (`lower`, 0,85×) | 190,1 KiB | 593,6 KiB | 3,122× [3,122, 3,122] | 3,122× [3,122, 3,122] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-rules-batch` | `rss` (`lower`, 0,80×) | 3 724 KiB | 6 042 KiB | 1,622× [1,606, 1,634] | 1,623× [1,609, 1,645] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-json-batch` | `first_response` (`lower`, 0,85×) | 719,5 µs | 995,4 µs | 1,383× [1,324, 1,470] | 1,371× [1,271, 1,492] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-json-batch` | `throughput` (`higher`, 1,15×) | 87937 op/s | 70611 op/s | 0,803× [0,769, 0,827] | 0,806× [0,778, 0,831] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-json-batch` | `heap` (`lower`, 0,85×) | 193,3 KiB | 1024,0 KiB | 5,298× [5,298, 5,298] | 5,298× [5,298, 5,298] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-json-batch` | `rss` (`lower`, 0,90×) | 3 724 KiB | 6 466 KiB | 1,736× [1,721, 1,759] | 1,738× [1,725, 1,765] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-json-batch` | `first_response` (`lower`, 0,85×) | 725,7 µs | 1214,8 µs | 1,674× [1,517, 1,833] | 1,670× [1,613, 1,717] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-json-batch` | `throughput` (`higher`, 1,20×) | 87882 op/s | 59040 op/s | 0,672× [0,657, 0,681] | 0,666× [0,654, 0,682] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-json-batch` | `heap` (`lower`, 0,70×) | 193,3 KiB | 1024,0 KiB | 5,298× [5,298, 5,298] | 5,298× [5,298, 5,298] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-json-batch` | `rss` (`lower`, 0,90×) | 3 728 KiB | 6 816 KiB | 1,828× [1,810, 1,857] | 1,827× [1,805, 1,852] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-json-batch` | `first_response` (`lower`, 0,85×) | 743,6 µs | 1234,7 µs | 1,660× [1,394, 1,825] | 1,665× [1,525, 1,732] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-json-batch` | `throughput` (`higher`, 1,15×) | 88478 op/s | 59488 op/s | 0,672× [0,656, 0,681] | 0,678× [0,649, 0,691] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-json-batch` | `heap` (`lower`, 0,85×) | 193,3 KiB | 1024,0 KiB | 5,298× [5,298, 5,298] | 5,298× [5,298, 5,298] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-json-batch` | `rss` (`lower`, 0,80×) | 3 720 KiB | 6 838 KiB | 1,838× [1,816, 1,871] | 1,830× [1,813, 1,856] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-plugin-events` | `first_response` (`lower`, 0,85×) | 203,1 µs | 386,4 µs | 1,903× [1,583, 2,422] | 2,042× [1,661, 2,161] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-plugin-events` | `throughput` (`higher`, 1,15×) | 2954889 op/s | 1484975 op/s | 0,503× [0,478, 0,520] | 0,506× [0,479, 0,520] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-plugin-events` | `heap` (`lower`, 0,85×) | 205,9 KiB | 841,3 KiB | 4,085× [4,085, 4,085] | 4,085× [4,085, 4,085] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-plugin-events` | `rss` (`lower`, 0,90×) | 3 728 KiB | 5 868 KiB | 1,574× [1,554, 1,590] | 1,569× [1,558, 1,589] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-plugin-events` | `first_response` (`lower`, 0,85×) | 188,9 µs | 311,6 µs | 1,649× [1,470, 1,845] | 1,524× [1,268, 1,831] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-plugin-events` | `throughput` (`higher`, 1,20×) | 2982718 op/s | 1912302 op/s | 0,641× [0,624, 0,652] | 0,631× [0,620, 0,663] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-plugin-events` | `heap` (`lower`, 0,70×) | 205,9 KiB | 883,6 KiB | 4,291× [4,291, 4,291] | 4,291× [4,291, 4,291] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-plugin-events` | `rss` (`lower`, 0,90×) | 3 748 KiB | 6 392 KiB | 1,705× [1,685, 1,741] | 1,697× [1,680, 1,734] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-plugin-events` | `first_response` (`lower`, 0,85×) | 195,3 µs | 335,7 µs | 1,719× [1,415, 1,980] | 1,752× [1,305, 2,085] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-plugin-events` | `throughput` (`higher`, 1,15×) | 2957195 op/s | 1834505 op/s | 0,620× [0,603, 0,656] | 0,623× [0,604, 0,640] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-plugin-events` | `heap` (`lower`, 0,85×) | 205,9 KiB | 883,6 KiB | 4,291× [4,291, 4,291] | 4,291× [4,291, 4,291] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-plugin-events` | `rss` (`lower`, 0,80×) | 3 712 KiB | 6 404 KiB | 1,725× [1,697, 1,744] | 1,705× [1,689, 1,732] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-host-bridge` | `first_response` (`lower`, 0,85×) | 155,1 µs | 301,6 µs | 1,945× [1,372, 2,371] | 2,137× [1,977, 2,773] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-host-bridge` | `throughput` (`higher`, 1,15×) | 22208340 op/s | 9175161 op/s | 0,413× [0,387, 0,430] | 0,410× [0,395, 0,430] | `confirmed_regression` / `confirmed_regression` |
| `nano_dev-host-bridge` | `heap` (`lower`, 0,85×) | 187,9 KiB | 32,1 KiB | 0,171× [0,171, 0,171] | 0,171× [0,171, 0,171] | `confirmed_simultaneous` / `confirmed_simultaneous` |
| `nano_dev-host-bridge` | `rss` (`lower`, 0,90×) | 3 698 KiB | 4 982 KiB | 1,347× [1,332, 1,365] | 1,346× [1,329, 1,365] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-host-bridge` | `first_response` (`lower`, 0,85×) | 145,8 µs | 337,6 µs | 2,315× [1,752, 2,793] | 2,675× [2,148, 2,897] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-host-bridge` | `throughput` (`higher`, 1,20×) | 21704345 op/s | 8199378 op/s | 0,378× [0,360, 0,400] | 0,375× [0,363, 0,394] | `confirmed_regression` / `confirmed_regression` |
| `core_dev-host-bridge` | `heap` (`lower`, 0,70×) | 187,9 KiB | 74,4 KiB | 0,396× [0,396, 0,396] | 0,396× [0,396, 0,396] | `confirmed_simultaneous` / `confirmed_simultaneous` |
| `core_dev-host-bridge` | `rss` (`lower`, 0,90×) | 3 712 KiB | 5 280 KiB | 1,422× [1,417, 1,443] | 1,440× [1,418, 1,455] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-host-bridge` | `first_response` (`lower`, 0,85×) | 143,0 µs | 296,8 µs | 2,075× [1,971, 2,630] | 2,150× [1,838, 2,883] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-host-bridge` | `throughput` (`higher`, 1,15×) | 22356462 op/s | 9279882 op/s | 0,415× [0,410, 0,449] | 0,414× [0,394, 0,427] | `confirmed_regression` / `confirmed_regression` |
| `full_dev-host-bridge` | `heap` (`lower`, 0,85×) | 187,9 KiB | 74,4 KiB | 0,396× [0,396, 0,396] | 0,396× [0,396, 0,396] | `confirmed_simultaneous` / `confirmed_simultaneous` |
| `full_dev-host-bridge` | `rss` (`lower`, 0,80×) | 3 710 KiB | 5 298 KiB | 1,428× [1,412, 1,439] | 1,430× [1,416, 1,462] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-promises-batch` | `first_response` (`lower`, 0,85×) | 667,3 µs | 656,7 µs | 0,984× [0,896, 1,151] | 1,051× [0,902, 1,176] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-promises-batch` | `throughput` (`higher`, 1,20×) | 481285 op/s | 485987 op/s | 1,010× [0,821, 1,144] | 0,881× [0,825, 1,040] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-promises-batch` | `heap` (`lower`, 0,70×) | 492,5 KiB | 1024,0 KiB | 2,079× [2,079, 2,079] | 2,079× [2,079, 2,079] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-promises-batch` | `rss` (`lower`, 0,90×) | 3 822 KiB | 6 518 KiB | 1,705× [1,689, 1,721] | 1,700× [1,684, 1,721] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-promises-batch` | `first_response` (`lower`, 0,85×) | 643,5 µs | 683,2 µs | 1,062× [0,919, 1,312] | 1,124× [0,995, 1,249] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-promises-batch` | `throughput` (`higher`, 1,15×) | 486019 op/s | 491869 op/s | 1,012× [0,885, 1,028] | 0,932× [0,822, 1,011] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-promises-batch` | `heap` (`lower`, 0,85×) | 492,5 KiB | 1024,0 KiB | 2,079× [2,079, 2,079] | 2,079× [2,079, 2,079] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-promises-batch` | `rss` (`lower`, 0,80×) | 3 834 KiB | 6 546 KiB | 1,707× [1,697, 1,734] | 1,705× [1,696, 1,736] | `confirmed_regression` / `confirmed_regression` |
| `nano_ctrl-reactivity-batch` | `first_response` (`lower`, 0,85×) | 369,7 µs | 675,7 µs | 1,827× [1,652, 1,973] | 1,885× [1,618, 2,480] | `confirmed_regression` / `confirmed_regression` |
| `nano_ctrl-reactivity-batch` | `throughput` (`higher`, 1,15×) | 1026560 op/s | 600548 op/s | 0,585× [0,574, 0,595] | 0,587× [0,570, 0,596] | `confirmed_regression` / `confirmed_regression` |
| `nano_ctrl-reactivity-batch` | `heap` (`lower`, 0,85×) | 286,2 KiB | 190,1 KiB | 0,664× [0,664, 0,664] | 0,664× [0,664, 0,664] | `confirmed_simultaneous` / `confirmed_simultaneous` |
| `nano_ctrl-reactivity-batch` | `rss` (`lower`, 0,90×) | 3 806 KiB | 5 236 KiB | 1,376× [1,348, 1,392] | 1,368× [1,351, 1,393] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-reactivity-batch` | `first_response` (`lower`, 0,85×) | 369,4 µs | 679,3 µs | 1,839× [1,551, 1,951] | 1,746× [1,490, 1,971] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-reactivity-batch` | `throughput` (`higher`, 1,20×) | 1016968 op/s | 563252 op/s | 0,554× [0,544, 0,559] | 0,546× [0,533, 0,554] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-reactivity-batch` | `heap` (`lower`, 0,70×) | 286,2 KiB | 232,4 KiB | 0,812× [0,812, 0,812] | 0,812× [0,812, 0,812] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-reactivity-batch` | `rss` (`lower`, 0,90×) | 3 832 KiB | 5 516 KiB | 1,439× [1,424, 1,463] | 1,457× [1,438, 1,475] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-reactivity-batch` | `first_response` (`lower`, 0,85×) | 374,6 µs | 665,4 µs | 1,776× [1,547, 1,958] | 1,851× [1,535, 2,139] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-reactivity-batch` | `throughput` (`higher`, 1,15×) | 1014924 op/s | 607460 op/s | 0,599× [0,578, 0,611] | 0,584× [0,572, 0,609] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-reactivity-batch` | `heap` (`lower`, 0,85×) | 286,2 KiB | 232,4 KiB | 0,812× [0,812, 0,812] | 0,812× [0,812, 0,812] | `confirmed_simultaneous` / `confirmed_simultaneous` |
| `full_ctrl-reactivity-batch` | `rss` (`lower`, 0,80×) | 3 838 KiB | 5 548 KiB | 1,446× [1,434, 1,465] | 1,454× [1,432, 1,477] | `confirmed_regression` / `confirmed_regression` |
| `nano_ctrl-deltablue-reuse` | `first_response` (`lower`, 0,85×) | 105200,3 µs | 163444,9 µs | 1,554× [1,348, 1,590] | 1,562× [1,338, 1,613] | `confirmed_regression` / `confirmed_regression` |
| `nano_ctrl-deltablue-reuse` | `throughput` (`higher`, 1,15×) | 95 op/s | 61 op/s | 0,645× [0,631, 0,741] | 0,646× [0,630, 0,749] | `confirmed_regression` / `confirmed_regression` |
| `nano_ctrl-deltablue-reuse` | `heap` (`lower`, 0,85×) | 552,7 KiB | 1024,0 KiB | 1,853× [1,853, 1,853] | 1,853× [1,853, 1,853] | `confirmed_regression` / `confirmed_regression` |
| `nano_ctrl-deltablue-reuse` | `rss` (`lower`, 0,90×) | 4 112 KiB | 6 600 KiB | 1,605× [1,594, 1,628] | 1,602× [1,585, 1,622] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-deltablue-reuse` | `first_response` (`lower`, 0,85×) | 105398,8 µs | 121970,3 µs | 1,157× [1,125, 1,171] | 1,162× [1,126, 1,387] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-deltablue-reuse` | `throughput` (`higher`, 1,20×) | 95 op/s | 82 op/s | 0,865× [0,855, 0,875] | 0,869× [0,860, 0,879] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-deltablue-reuse` | `heap` (`lower`, 0,70×) | 552,7 KiB | 1024,0 KiB | 1,853× [1,853, 1,853] | 1,853× [1,853, 1,853] | `confirmed_regression` / `confirmed_regression` |
| `core_ctrl-deltablue-reuse` | `rss` (`lower`, 0,90×) | 4 108 KiB | 6 908 KiB | 1,682× [1,661, 1,708] | 1,677× [1,664, 1,699] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-deltablue-reuse` | `first_response` (`lower`, 0,85×) | 106977,0 µs | 119492,6 µs | 1,117× [1,087, 1,160] | 1,118× [1,101, 1,150] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-deltablue-reuse` | `throughput` (`higher`, 1,15×) | 94 op/s | 84 op/s | 0,892× [0,875, 0,906] | 0,890× [0,869, 0,901] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-deltablue-reuse` | `heap` (`lower`, 0,85×) | 552,7 KiB | 1024,0 KiB | 1,853× [1,853, 1,853] | 1,853× [1,853, 1,853] | `confirmed_regression` / `confirmed_regression` |
| `full_ctrl-deltablue-reuse` | `rss` (`lower`, 0,80×) | 4 088 KiB | 6 960 KiB | 1,703× [1,682, 1,720] | 1,692× [1,683, 1,721] | `confirmed_regression` / `confirmed_regression` |

## 7. AG5 — Registro de aplicaciones reservadas selladas para AQ

> **Reserva científica estricta:** las cuatro aplicaciones de `benchmarks/heldout/` permanecen selladas hasta la certificación independiente `AQ`. En `AG` solo se verificó código de salida `0` y coincidencia exacta de oráculo; **no se han medido ni divulgado tiempos, RSS ni heap**.

| Archivo | Versión | Dominio | SHA-256 (16 hex) | Oráculo | Perfiles | Destinos verificados |
|---|---|---|---|---|---|---|
| `heldout-data-transform.js` | `1.0.0` | Transformación de datos | `222e7a2d7558acd4` | `800:38695758:4373741:830139` | nano, core, full | `16/16` (`exit 0`, oráculo exacto) |
| `heldout-host-integration.js` | `1.0.0` | Integración con host | `ceec81bfaf2988c1` | `928:0:272:4600` | nano, core, full | `16/16` (`exit 0`, oráculo exacto) |
| `heldout-object-logic.js` | `1.0.0` | Lógica con objetos | `731dfdafaf60b273` | `830:1670:15122` | nano, core, full | `16/16` (`exit 0`, oráculo exacto) |
| `heldout-text-engine.js` | `1.0.0` | Motor de texto | `8e1f8399777b9e49` | `355:343295961` | nano, core, full | `16/16` (`exit 0`, oráculo exacto) |

Los 16 destinos verificados por `benchmarks/experiments/validate_heldout_compat.py` son: `boa-src`, `hermes-bc`, `jerryscript-snap`, `jsc-jit`, `jsc-jitless`, `mquickjs-bc`, `negu-core-t0-bc`, `negu-core-t1-bc`, `negu-full-t1-bc`, `negu-nano-t0-bc`, `quickjs-ng-bc`, `quickjs-ng-src`, `v8-node-jit`, `v8-node-jitless`, `xs-bc`, `xs-src`.

## 8. AG7 — Atribución de costes y top 3 fuentes de ahorro por perfil

### 8.1 Micro-suite controlada de 5 ejes (`benchmarks/experiments/ag7_attribution.py`)

Coste marginal `ns/op` descontando el arranque vacío de cada motor (`print(0)`). Coincidencia de oráculo `17/17 × 7` configuraciones.

Arranques de referencia en micro-suite (`ms`): `nano` 2,819, `core_t0` 3,358, `core` 5,226, `full` 5,107, `mquickjs` 2,266, `quickjs-ng` 4,239, `hermes` 10,484.

| Micro-carga | Ops | Nano | Core T0 | Core T1 | Full T1 | MicroQuickJS | QuickJS-ng | Static Hermes |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `e1_global_loop` | 2 000 000 | 149,1 | 162,2 | 138,6 | 133,2 | 67,5 | 48,6 | 99,8 |
| `e1_local_loop` | 2 000 000 | 101,7 | 92,3 | 81,7 | 90,0 | 58,6 | 47,8 | 44,6 |
| `e1_captured_loop` | 2 000 000 | 98,3 | 104,6 | 95,5 | 104,2 | 59,4 | 50,6 | 46,8 |
| `e2_direct_nocap` | 500 000 | 152,2 | 186,6 | 166,6 | 154,7 | 71,9 | 57,7 | 22,1 |
| `e2_direct_readonly_cap` | 500 000 | 150,9 | 165,1 | 156,7 | 195,3 | 54,2 | 46,8 | 1,0 |
| `e2_closure_mutable` | 500 000 | 164,3 | 246,0 | 178,2 | 150,0 | 38,7 | 32,2 | 6,4 |
| `e2_indirect_array` | 500 000 | 142,5 | 153,3 | 148,9 | 151,7 | 49,7 | 44,8 | 18,2 |
| `e3_own_prop` | 500 000 | 38,6 | 46,4 | 33,3 | 33,9 | 12,9 | 11,0 | 0,0 |
| `e3_proto_1hop` | 500 000 | 132,7 | 153,8 | 122,1 | 113,0 | 29,0 | 48,1 | 0,0 |
| `e3_proto_2hop` | 500 000 | 135,6 | 157,7 | 122,1 | 116,8 | 29,7 | 51,3 | 19,9 |
| `e4_mono_get` | 400 000 | 38,9 | 48,9 | 31,4 | 31,2 | 11,8 | 8,1 | 0,0 |
| `e4_poly4_get` | 400 000 | 55,9 | 67,0 | 50,4 | 48,6 | 20,3 | 16,2 | 2,0 |
| `e4_mega12_get` | 400 000 | 55,0 | 56,2 | 55,2 | 59,0 | 22,7 | 19,2 | 9,4 |
| `e4_create_transition` | 100 000 | 197,9 | 218,7 | 98,3 | 89,3 | 278,2 | 152,2 | 0,0 |
| `e5_rope_concat_only` | 50 000 | 29,4 | 39,2 | 0,0 | 0,0 | 7657,8 | 0,5 | 0,0 |
| `e5_rope_flatten_charcode` | 50 000 | 34,4 | 47,6 | 12,3 | 13,0 | 7699,3 | 0,0 | 0,0 |
| `e5_slice_compare` | 20 000 | 14713,4 | 14683,3 | 14610,6 | 14473,1 | 224,3 | 0,0 | 0,0 |

> **Nota sobre filas `0,0 ns/op` de Static Hermes:** la referencia vacía `print(0)` de Hermes registró `10,484 ms` (alta dispersión de arranque frío), por encima de la mediana cálida de 6 micro-cargas cortas (`e3_own_prop` `8,033 ms`, `e4_mono_get` `7,175 ms`, `e4_create_transition` `8,554 ms`, `e5_rope_concat_only` `4,971 ms`, `e5_rope_flatten_charcode` `5,018 ms`, `e5_slice_compare` `4,848 ms`); el recorte marginal `máx(0, med − startup)` fija `0,0 ns/op` en esas celdas.

### 8.2 Trabajo de VM, estadísticas T1, asignaciones y sobrecoste de contadores

| Carga | Core T0 insns | Core T1 insns | Core T1 wall (µs) | T1 get hits/misses | T1 set hits/misses | T1 proto hits | Megamórf. | Loop hits | Allocs (B) | GC cols (pausas µs) | Top 3 opcodes muestreados (Core T1) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| `startup` | 14 | 14 | 16,6 | 0/0 | 0/0 | 0 | 0 | 0 | 71 857 | 0 (0) |  |
| `fibonacci` | 11 827 266 | 11 827 266 | 82401,4 | 0/0 | 0/0 | 0 | 0 | 0 | 72 084 | 0 (0) | `LDA`:5025, `STA`:5021, `SUB_I8`:2054 |
| `arithmetic-loop` | 160 000 022 | 160 000 022 | 1092852,5 | 0/0 | 0/0 | 0 | 0 | 10 000 000 | 71 865 | 0 (0) | `LOAD_GLOBAL`:312500 |
| `string-build` | 1 345 406 | 1 345 406 | 12710,4 | 0/0 | 0/0 | 0 | 0 | 102 062 | 4 871 938 | 3 (635) | `LOAD_GLOBAL`:609, `STA`:422, `STORE_GLOBAL`:398 |
| `array-ops` | 41 947 443 | 41 947 443 | 432142,2 | 499 999/2 | 0/0 | 499 999 | 0 | 1 000 000 | 72 580 | 1 (41) | `LDA`:46772, `STA`:10742, `LOAD_GLOBAL`:5861 |
| `object-shapes` | 11 800 044 | 11 800 044 | 158218,3 | 799 996/4 | 599 997/3 | 199 999 | 0 | 400 000 | 16 072 163 | 5 (4277) | `LOAD_GLOBAL`:7032, `STA`:4295, `GET_PROP`:1953 |
| `closures` | 13 038 039 | 13 038 039 | 113372,3 | 999/1 | 0/0 | 999 | 0 | 501 500 | 472 240 | 0 (0) | `STA`:5894, `LOAD_GLOBAL`:5843, `ADD`:3907 |
| `app-bundle` | 24 516 | 24 516 | 800,3 | 158/162 | 0/560 | 0 | 0 | 320 | 313 162 | 0 (0) | `STA`:17, `LDA`:4, `LDK`:4 |
| `richards` | 115 056 421 | 115 056 421 | 1247319,6 | 20 186 524/606 | 5 068 524/206 | 4 046 409 | 0 | 1 164 400 | 368 345 | 0 (0) | `STA`:53226, `GET_PROP`:39314, `LD_THIS`:34208 |
| `deltablue` | 158 956 887 | 158 956 887 | 1876592,2 | 31 560 821/1 445 | 2 211 922/22 177 | 11 271 028 | 0 | 1 688 900 | 23 550 804 | 26 (6178) | `STA`:83092, `GET_PROP`:65317, `LD_THIS`:38174 |

Sobrecoste de instrumentación (`counters ON` vs `--no-counters`, mismo binario, mediana de 3 pasadas instrumentadas frente a 5 sin contadores):

| Carga | Core T0 (%) | Core T1 (%) | Full T1 (%) |
|---|---:|---:|---:|
| `startup` | 861,9 % | 672,6 % | 667,0 % |
| `fibonacci` | -16,5 % | 5,2 % | 67,7 % |
| `arithmetic-loop` | -32,5 % | 76,5 % | 98,7 % |
| `string-build` | -26,4 % | -16,5 % | 92,2 % |
| `array-ops` | 7,0 % | 2,7 % | 47,9 % |
| `object-shapes` | -7,3 % | 37,2 % | 40,0 % |
| `closures` | -35,3 % | 7,5 % | 73,8 % |
| `app-bundle` | 34,8 % | 46,5 % | 65,2 % |
| `richards` | 2,1 % | 50,1 % | 66,3 % |
| `deltablue` | 3,4 % | 39,3 % | 55,2 % |

### 8.3 Auditoría de tamaño de código y marcos de pila (`asm_audit.txt`)

Extracto de funciones calientes y de inicialización (`size`, `nm`, `objdump`):

```text
=== SECTION SIZES (size) ===
[nano] (1314464 B)
text	   data	    bss	    dec	    hex	filename
1051933	  26904	    402	1079239	 1077c7	/home/deiver/Documents/Projects/javascript/NeguEngine/benchmarks/results/ag-baseline/bins/nano
[negu] (3336504 B)
text	   data	    bss	    dec	    hex	filename
2810363	  70152	    962	2881477	 2bf7c5	/home/deiver/Documents/Projects/javascript/NeguEngine/benchmarks/results/ag-baseline/bins/negu
[negu-full] (3458816 B)
text	   data	    bss	    dec	    hex	filename
2912163	  70528	   1194	2983885	 2d87cd	/home/deiver/Documents/Projects/javascript/NeguEngine/benchmarks/results/ag-baseline/bins/negu-full
[mh-nano] (1315032 B)
text	   data	    bss	    dec	    hex	filename
1051981	  26904	    354	1079239	 1077c7	/home/deiver/Documents/Projects/javascript/NeguEngine/benchmarks/results/ag-baseline/bins/mh-nano
[mh-core] (2043032 B)
text	   data	    bss	    dec	    hex	filename
1717946	  32848	   4282	1755076	 1ac7c4	/home/deiver/Documents/Projects/javascript/NeguEngine/benchmarks/results/ag-baseline/bins/mh-core
[mh-full] (2058592 B)
text	   data	    bss	    dec	    hex	filename
1727410	  32920	   2946	1763276	 1ae7cc	/home/deiver/Documents/Projects/javascript/NeguEngine/benchmarks/results/ag-baseline/bins/mh-full

=== HOT FUNCTION DISASSEMBLY METRICS: nano ===
  size= 16191 B | insns= 3574 | frame~=  232 B | rsp_refs= 400 | calls= 66 | <negu_vm::Runner<true>>::dispatch_until::<<negu_vm::Runner<true>>::run_until_depth::{closure#0}>
  size= 14432 B | insns= 3218 | frame~= 1176 B | rsp_refs= 830 | calls=175 | negu_builtins::bootstrap_with_library::<false>
  size=  1157 B | insns=  275 | frame~=  152 B | rsp_refs=  53 | calls= 13 | <negu_vm::Runner<true>>::push_call_from_regs_with_nt
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>

=== HOT FUNCTION DISASSEMBLY METRICS: negu ===
  size= 21526 B | insns= 4746 | frame~=  552 B | rsp_refs= 796 | calls= 84 | <negu_vm::Runner>::dispatch_until::<<negu_vm::Runner>::run_until_depth::{closure#0}>
  size= 16772 B | insns= 3757 | frame~= 1400 B | rsp_refs= 995 | calls=208 | negu_builtins::bootstrap_with_library::<true>
  size=  1513 B | insns=  368 | frame~=   88 B | rsp_refs=  36 | calls= 10 | <negu_vm::tier1::Tier1State>::record_get_proto
  size=  1229 B | insns=  294 | frame~=  152 B | rsp_refs=  52 | calls= 13 | <negu_vm::Runner>::push_call_from_regs_with_nt
  size=  1102 B | insns=  269 | frame~=   24 B | rsp_refs=   4 | calls=  4 | <negu_vm::tier1::Tier1State>::ensure_table_for_write
  size=   743 B | insns=  197 | frame~=    0 B | rsp_refs=   1 | calls=  5 | <negu_vm::tier1::Tier1State>::record_get_own
  size=   685 B | insns=  183 | frame~=    0 B | rsp_refs=   1 | calls=  5 | <negu_vm::tier1::Tier1State>::record_set_own
  size=   522 B | insns=  150 | frame~=    0 B | rsp_refs=   0 | calls=  8 | <negu_vm::tier1::Tier1State>::register_or_reuse_module
  size=   510 B | insns=  139 | frame~=    0 B | rsp_refs=   2 | calls=  4 | <negu_vm::tier1::Tier1State>::record_set_transition
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>
  size=   160 B | insns=   47 | frame~=    0 B | rsp_refs=   0 | calls=  1 | <negu_vm::tier1::Tier1State>::lookup_get_proto_poly
  size=   153 B | insns=   47 | frame~=    0 B | rsp_refs=   0 | calls=  1 | <negu_vm::tier1::Tier1State>::find_slot_read_probe
  size=    88 B | insns=   24 | frame~=    0 B | rsp_refs=   1 | calls=  0 | <negu_vm::tier1::Tier1State>::lookup_get_proto_inline_poly
  size=    85 B | insns=   26 | frame~=    0 B | rsp_refs=   0 | calls=  0 | <negu_vm::tier1::Tier1State>::lookup_get_own_poly
  size=    85 B | insns=   26 | frame~=    0 B | rsp_refs=   0 | calls=  0 | <negu_vm::tier1::Tier1State>::lookup_set_own_poly

=== HOT FUNCTION DISASSEMBLY METRICS: negu-full ===
  size= 21061 B | insns= 4601 | frame~=  488 B | rsp_refs= 843 | calls= 81 | <negu_vm::Runner>::dispatch_until::<negu_vm::debug::run_debug_session::{closure#0}>
  size= 20153 B | insns= 4451 | frame~=  456 B | rsp_refs= 651 | calls= 81 | <negu_vm::Runner>::dispatch_until::<<negu_vm::Runner>::run_until_depth::{closure#0}>
  size= 16772 B | insns= 3757 | frame~= 1400 B | rsp_refs= 995 | calls=208 | negu_builtins::bootstrap_with_library::<true>
  size=  1513 B | insns=  368 | frame~=   88 B | rsp_refs=  36 | calls= 10 | <negu_vm::tier1::Tier1State>::record_get_proto
  size=  1229 B | insns=  294 | frame~=  152 B | rsp_refs=  52 | calls= 13 | <negu_vm::Runner>::push_call_from_regs_with_nt
  size=   894 B | insns=  224 | frame~=   56 B | rsp_refs=  37 | calls= 10 | <negu_vm::tier1::Tier1State>::ensure_table_for_write
  size=   743 B | insns=  197 | frame~=    0 B | rsp_refs=   1 | calls=  5 | <negu_vm::tier1::Tier1State>::record_get_own
  size=   685 B | insns=  183 | frame~=    0 B | rsp_refs=   1 | calls=  5 | <negu_vm::tier1::Tier1State>::record_set_own
  size=   522 B | insns=  150 | frame~=    0 B | rsp_refs=   0 | calls=  8 | <negu_vm::tier1::Tier1State>::register_or_reuse_module
  size=   510 B | insns=  139 | frame~=    0 B | rsp_refs=   2 | calls=  4 | <negu_vm::tier1::Tier1State>::record_set_transition
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>
  size=   215 B | insns=   66 | frame~=    0 B | rsp_refs=   0 | calls=  4 | core::ptr::drop_glue::<negu_vm::tier1::Tier1State>
  size=   160 B | insns=   47 | frame~=    0 B | rsp_refs=   0 | calls=  1 | <negu_vm::tier1::Tier1State>::lookup_get_proto_poly
  size=   153 B | insns=   47 | frame~=    0 B | rsp_refs=   0 | calls=  1 | <negu_vm::tier1::Tier1State>::find_slot_read_probe
  size=    88 B | insns=   24 | frame~=    0 B | rsp_refs=   1 | calls=  0 | <negu_vm::tier1::Tier1State>::lookup_get_proto_inline_poly
  size=    85 B | insns=   26 | frame~=    0 B | rsp_refs=   0 | calls=  0 | <negu_vm::tier1::Tier1State>::lookup_get_own_poly
  size=    85 B | insns=   26 | frame~=    0 B | rsp_refs=   0 | calls=  0 | <negu_vm::tier1::Tier1State>::lookup_set_own_poly
```

### 8.4 Top 3 fuentes de ahorro principales por perfil (Nano, Core, Full)

Priorizadas por milisegundos y KiB recuperables según §4.4, §5.2–§5.4, §6 y §8.1–§8.3, sin sumar ahorros solapados y enlazadas directamente a las etapas **AH–AK**:

#### Nano (referencias principales: MicroQuickJS `.bc`, Moddable XS `.xsb`, JerryScript `.snap`)

| Prioridad | Fuente de coste medida | Impacto cuantificado (ms / KiB) | Etapa destino |
|---:|---|---|---|
| **1** | **Llamadas, closures mutables y métodos de prototipo** (`e2_closure_mutable` `164,3` vs. `38,7 ns/op` mqjs; `e2_direct_nocap` `152,2` vs. `71,9`; `e3_proto_1hop` `132,7` vs. `29,0`; `e4_mono_get` `38,9` vs. `11,8`; `dispatch_until` `16 191 B`, `400` `rsp_refs`, `push_call_from_regs_with_nt` `1 157 B`). | Hasta **`951,694 ms`** (`deltablue`), **`728,121 ms`** (`richards`), **`55,950 ms`** (`closures`), **`69,326 ms`** (`object-shapes`), **`24,160 ms`** (`fibonacci`) frente a MicroQuickJS; `dev-rules-batch` `0,463×` y `dev-plugin-events` `0,503×` throughput frente a QJS. | **AJ1–AJ3 / AK1 / AL2** |
| **2** | **Arranque frío y `bootstrap_with_library::<false>`** (`--noop` `963,4 µs`, `+255,2 µs` sobre `empty-bin`; `context_create_ns` **`224,6 µs`** = `82,9 %` de las fases JS internas; `bootstrap_with_library::<false>` `14 432 B`, marco `1 176 B`, `830` `rsp_refs`, `175` llamadas). | **`0,484 ms` (`44,1 %`)** y **`1 213 KiB` RSS** frente a MicroQuickJS; **`0,442 ms` (`39,3 %`)** y **`608 KiB` RSS** frente a JerryScript en `startup`. | **AH1–AH2 / AL1** |
| **3** | **Slicing de ropes y presión/picos de memoria** (`e5_slice_compare` **`14 713,4 ns/op`** vs. `224,3` mqjs, `65,6×`; `dev-json-batch` pico de heap `1 048 581 B` = `5,30×` QJS y `296,12 KiB/ctx` a `n = 100` `shared` vs. `112,56 KiB/ctx` vacío). | Hasta **`6 530 KiB`** (`object-shapes`), **`3 925 KiB`** (`string-build`) y **`1 869 KiB`** (`deltablue`) de RSS frente a JerryScript; **`1 497 KiB`** (`app-bundle`) y **`1 482 KiB`** (`closures`) frente a MicroQuickJS. | **AI3–AI5 / AL1** |

#### Core (referencias principales: QuickJS-ng `.bc`/`.src`, Boa `.src`)

| Prioridad | Fuente de coste medida | Impacto cuantificado (ms / KiB) | Etapa destino |
|---:|---|---|---|
| **1** | **Despacho T1, globales en bucles, closures y resolución de prototipos** (`e1_global_loop` `138,6` vs. `48,6 ns/op` QJS; `e2_closure_mutable` `178,2` vs. `32,2`; `e2_direct_nocap` `166,6` vs. `57,7`; `e3_proto_1hop` `122,1` vs. `48,1`; `e4_mono_get` `31,4` vs. `8,1`; `richards` `115,1 M` insns / `4,05 M` `proto_hits`; `deltablue` `159,0 M` insns / `11,27 M` `proto_hits`; `dispatch_until` `21 526 B`, marco **`552 B`**, `796` `rsp_refs`, `84` llamadas). | Hasta **`368,503 ms`** (`arithmetic-loop`), **`307,790 ms`** (`deltablue`), **`230,715 ms`** (`richards`), **`61,648 ms`** (`closures`), **`52,535 ms`** (`fibonacci`) frente a QuickJS-ng (`.bc`). | **AJ1–AJ4 / AK1–AK2 / AM2** |
| **2** | **Arranque frío y `context_create_ns` de la biblioteca moderna** (`--noop` `942,6 µs`, `+234,4 µs` sobre `empty-bin`; `context_create_ns` **`588,3 µs`** = `90,1 %` de las fases JS internas; `bootstrap_with_library::<true>` `16 772 B`, marco **`1 400 B`**, `995` `rsp_refs`, `208` llamadas). | **`1,214 ms` (`56,3 %`)** y **`1 406 KiB` RSS** (`.bc`) / **`0,872 ms` (`38,8 %`)** y **`1 919 KiB` RSS** (`.src`) en `startup` frente a QuickJS-ng. | **AH1–AH3 / AM1** |
| **3** | **Memoria por contexto, umbral inicial de heap (`1 MiB`) y slicing de cadenas** (`empty` `n = 100` **`262,64 KiB/ctx`** vs. `165,68 KiB/ctx` QJS; `dev-json-batch` `463,72 KiB/ctx` `shared` y pico `1 048 562 B` = `5,30×` QJS; `dev-rules-batch` `3,12×`, `ctrl-promises-batch` `2,08×`, `ctrl-deltablue-reuse` `1,85×`; `e5_slice_compare` **`14 610,6 ns/op`** vs. `0,0` marginales en QJS). | **`≥ 62,6 KiB/ctx`** para alcanzar `≤ 200 KiB/ctx` en `empty` `n = 100`; **`4 742 KiB` RSS (`58,5 %`)** y **`3,944 ms`** en `string-build` (`.bc`); **`2 726 KiB` RSS** en `deltablue` frente a QuickJS-ng. | **AI1–AI5 / AM1** |

#### Full (referencia principal: Static Hermes `.hbc`/`.src`; controles AG6: JSC, V8-Node)

| Prioridad | Fuente de coste medida | Impacto cuantificado (ms / KiB) | Etapa destino |
|---:|---|---|---|
| **1** | **Llamadas, closures y métodos heredados en VM T1** (Full ya cumple RSS `≤ 0,80×` y arranque `≤ 0,511×` frente a Hermes; en micro-suite `e2_direct_nocap` `154,7` vs. `22,1 ns/op` Hermes, `e2_closure_mutable` `150,0` vs. `6,4`, `e3_proto_2hop` `116,8` vs. `19,9`; `negu-full` enlaza dos `dispatch_until` de `21 061 B` y `20 153 B`, marcos `488 B`/`456 B`, `843`/`651` `rsp_refs`). | Hasta **`915,649 ms`** (`deltablue`), **`611,643 ms`** (`richards`), **`191,984 ms`** (`arithmetic-loop`), **`57,988 ms`** (`closures`), **`53,115 ms`** (`fibonacci`) y **`50,831 ms`** (`object-shapes`) frente a Static Hermes (`.hbc`). | **AJ1–AJ4 / AK1–AK2 / AN1–AN2** |
| **2** | **Slicing de ropes y temporales de `string-build` / JSON / promesas** (`e5_slice_compare` **`14 473,1 ns/op`** vs. `4,848 ms` totales en Hermes; `dev-json-batch` y `ctrl-promises-batch` alcanzan picos de `1 048 562 B` y `1 048 576 B`). | **`3,127 ms` (`25,2 %`, `.hbc`)** en `string-build` frente a Hermes; reducción de pico de heap `≥ 20 %` en cargas persistentes (`AI`). | **AI3–AI4 / AN3** |
| **3** | **Creación de contexto y memoria por instancia (`AH`/`AI` propios de Full)** (`context_create_ns` frío **`683,4 µs`** = `89,7 %` de las fases internas sobre `--noop` `1 068,2 µs`; `empty` `n = 100` `262,60 KiB/ctx`; `dev-json-batch` `463,76 KiB/ctx`). | Meta de salida AH: **`≥ 20 %`** menos en creación/instalación (`≥ 137 µs` solo en `context_create_ns`) preservando `≤ 0,60×` frente a Hermes; recortar picos `n = 100` en `AI`. | **AH2–AH4 / AI2 / AN1** |

## 9. Verificación de la puerta de salida de AG

| Criterio de salida AG | Medido | Estado |
|---|---|---|
| Dos sesiones independientes S1/S2 por serie disponible | `28` parejas × S1/S2 = `56` corridas (`ag1` + `ag6` + `mh` + `ext`), más `ag4` S1/S2 | `PASS` |
| Cero pares inválidos y `100 %` salidas cotejadas | `0` inválidos, `0` RSS enmascarados, `0` errores de salida | `PASS` |
| Fila explícita con causa para cada métrica ausente | §4.2 (`d8`, SpiderMonkey `sin evidencia`) y §5.5 (heap/multi-instancia) | `PASS` |
| Error de la sonda de bytes `≤ 1,0 %` en calibración | Negu Core/Full `0,0101 %`, QuickJS-ng `0,2402 %` (directa `0,0000 %`) | `PASS` |
| `≥ 90 %` del tiempo de pared del arranque frío explicado | Nano `97,83 %`, Core `98,64 %`, Full `100,45 %`, QuickJS-ng `96,75 %` | `PASS` |
| Coste por operación y top 3 fuentes de ahorro por perfil | §8.1–§8.4 (`attribution.json`, `vm_work_profile`, `asm_audit.txt`) | `PASS` |
| Aplicaciones AG5 selladas sin tiempos divulgados | §7 (`4/4`, `16/16` compat, cero tiempos/RSS/heap) | `PASS` |
| Sin modificar crates del motor | Cero cambios en `negu-{runtime,gc,bytecode,builtins,vm,compiler,cli}` y `negu-engine/src/` | `PASS` |

