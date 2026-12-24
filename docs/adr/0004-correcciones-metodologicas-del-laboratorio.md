# ADR-0004: Correcciones metodológicas del laboratorio y eliminación de `libc`

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 0 (corrección de puerta de salida)
- **Especificación v4.0:** secciones 20, 21, 22, 24

## Contexto

Una auditoría del laboratorio tras ADR-0002 y ADR-0003 detectó defectos que
invalidaban parcialmente la primera línea base publicada:

1. **Herencia de RSS del proceso padre:** en Linux, `fork()`, `vfork()` y
   `posix_spawn()` heredan `mm->hiwater_rss` en el `execve()` inicial, por lo
   que `wait4()` desde `negu-lab` devolvía `max(RSS_padre, RSS_hijo)`. Los
   motores ligeros quedaban planos en `2488–2604 KiB` (inflando `mquickjs`
   desde `1508 KiB` reales en hasta +73% y enmascarando a `negu` release).
2. **Paridad y reporte de toolchain:** `mquickjs` se compilaba con su
   `CONFIG_SMALL=y` por defecto (`-Os -g`), inflando el tamaño de archivo a
   `895 KiB` por `debug_info` mientras el reporte declaraba `-O3 -DNDEBUG`.
   `qjs-bcrun` se compilaba con `-O2` (sin `-DNDEBUG`), sin comprobar
   actualidad ni incluir su tamaño ni el de `libqjs-libc.a`. Tampoco se
   publicaban `text/data/bss`, compilador/banderas reales por motor ni
   dependencias dinámicas (`ldd`, como `libicu*` en Hermes aunque
   `HERMES_ENABLE_INTL = OFF`).
3. **Techo de memoria desigual:** `mquickjs` corría con su límite por defecto
   de `16 MiB`, fallando en `object-shapes` con `InternalError: out of memory`
   mientras `quickjs-ng` y `hermes` no tenían ese límite.
4. **Distorsiones en reporte y validación:** la tabla de coste marginal
   truncaba valores negativos con `.max(0.0)` (mostrando `0.0 µs` cuando
   `hermes/app-bundle@hbc` quedó `66 µs` por debajo de `startup@hbc`) y
   usaba pisos de arranque hardcodeados; `report.rs` ignoraba `mismatch`
   interno y `failures`; `compile_bytecode` embebía rutas absolutas del host;
   y `include_first` generaba `n = 31` en vez de `30`.
5. **Calidad de cargas:** `array-ops.js` llamaba `a.sort()` sin comparador
   sobre números (orden lexicográfico como strings) y `object-shapes.js`
   calculaba `o.x + o.y - o.z`, cuyo checksum siempre era `0`.
6. **Versionado en documentos:** `README.md` y el comentario de `CMAKE_VERSION`
   seguían mencionando Hermes v0.13.0 mientras `engines.toml` y
   `PROVENANCE.txt` fijan Static Hermes (`2d30846`, rama `static_h`, bytecode
   v99). Por respeto a la inmutabilidad de ADRs aceptados (`AGENTS.md` §9),
   ADR-0002 y ADR-0003 no se reescriben; este ADR los corrige y refina.

## Opciones consideradas

### Opción A: lanzador mínimo `rss-run.c` sin `libc` en Rust (adoptada)

- Un ejecutable C mínimo (`benchmarks/loaders/rss-run.c`, compilado con
  `gcc -O3 -DNDEBUG`) realiza `fork()`/`execvp()`/`wait4()` con
  `CLOCK_MONOTONIC` y lee `VmRSS:` de `/proc/self/status` (lo que `dup_mm()`
  copia en Linux en `fork()`, no `signal->maxrss` heredado de `negu-lab`).
- Coste: una segunda utilidad C pequeña de soporte del laboratorio junto a
  `qjs-bcrun.c`.
- Beneficio: RSS real de motores ligeros sin máscara del padre, detección
  automática de enmascaramiento (`parent_maxrss_kib`), **cero dependencias
  externas** y **cero `unsafe` en Rust** en todo el workspace (incluyendo
  `negu-lab`).

### Opción B: mantener `libc` en `negu-lab` usando `vfork()` / `posix_spawn()`

- Descartada con evidencia empírica: en Linux 7.0, incluso `vfork()` y
  `posix_spawn()` desde un padre de `20 MiB` devolvieron `21988 KiB` para
  `mqjs` y `negu` porque `execve()` contabiliza el `hiwater_rss` previo antes
  de reemplazar el espacio de direcciones.

### Opción C: posponer correcciones y mantener las cifras con advertencias

- Descartada: viola la sección 21 de la especificación y compromete las
  decisiones de la Fase 1 (ISA y Compact64) que dependen de líneas base
  fiables.

## Decisión

1. **Medición de RSS y tiempo:** adoptar `benchmarks/loaders/rss-run.c`
   (`gcc -O3 -DNDEBUG`), eliminar `libc` de `benchmarks/lab/Cargo.toml` y
   eliminar el único bloque `#[allow(unsafe_code)]` del workspace. Verificar
   el aislamiento con una prueba automatizada en `negu-lab` que infla el
   proceso de prueba en `20 MiB`.
2. **Paridad de compilación y metadatos completos:**
   - Compilar `mquickjs` con `CONFIG_SMALL=`, `-O3 -DNDEBUG` y sin `-g` (con
     archivo marcador `.negu-build-flags` para forzar `make clean` si cambian
     las banderas).
   - Compilar `qjs-bcrun.c` con `gcc -O3 -DNDEBUG`, reconstruirlo si cambian
     su fuente o `libqjs.a`, añadir `JS_ResolveModule`,
     `js_module_set_import_meta`, `js_std_loop(ctx)`, `#include <stdint.h>` y
     comprobaciones de error/NULL.
   - Incluir `qjs-bcrun` y `libqjs-libc.a` en `extra_measure_files`.
   - Reportar tamaño de archivo CLI, secciones `text/data/bss` (`size`),
     compilador/banderas reales por motor (incluyendo `gcc-13` y `Intl=OFF` en
     Hermes) y librerías dinámicas (`ldd`).
3. **Techo de memoria explícito en MicroQuickJS:** añadir `run_args =
   ["--memory-limit", "64M"]` y `run_bc_args = ["--memory-limit", "64M", "-b"]`
   para evaluar equivalencia funcional sin OOM artificial en `object-shapes`.
   Documentar explícitamente su efecto en `string-build` (expansión del heap
   hasta el límite de 64 MiB).
4. **Rigor del harness y reporte:**
   - `include_first` ejecuta exactamente `COLD_START_RUNS` (`30`) muestras.
   - `compile_bytecode` corre con `cwd = workloads/` y ruta relativa (sin
     rutas absolutas embebidas), 1 warmup y mediana de 5 eliminando el
     artefacto previo y exigiendo tamaño > 0.
   - La tabla de coste marginal no trunca negativos (`.max(0.0)` eliminado),
     muestra signo explícito y marca `dentro del ruido` cuando `|delta| <=
     startup.stdev`. Los pisos de arranque se calculan dinámicamente.
   - La validación cruzada verifica `failures`, `mismatch` interno,
     `stdout_truncated`, `stdout_invalid_utf8`, series omitidas (`_omitted`) y
     distingue series únicas (`negu-suma`).
   - Endurecer `manifest.rs` (escapes, comas en listas, rechazo de duplicados
     y nombres inválidos), timestamp único, escapado JSON completo, limpieza
     RAII de temporales y validación de `HEAD`/tags/`PROVENANCE.txt` en
     `setup.rs`. `negu-lab report` devuelve error explícito (`Unsupported`) en
     lugar de éxito ficticio.
5. **Cargas:** `array-ops.js` usa comparador numérico
   (`function (x, y) { return x - y; }`) y `object-shapes.js` usa un checksum
   no nulo (`(checksum + o.x + o.y * 3 + o.z * 5) % 1000000007`). Sus cifras
   no deben compararse directamente con las corridas previas a ADR-0004.
   `app-bundle.js` se conserva intacto para continuidad del ratio de bytecode.
6. **Núcleo Rust y CI:** `negu-cli` formatea `Infinity`/`-Infinity`/`NaN` al
   estilo ECMAScript; se añaden pruebas en `negu-compiler`, `negu-vm`,
   `negu-engine` (incluyendo ejecución sin feature `compiler`), `negu-cli` y
   `negu-lab`. CI fija Rust `1.97.1` y ejecuta
   `cargo test -p negu-engine --no-default-features`.

## Evidencia

Corrida limpia del 2026-12-24 (`benchmarks/results/20261224T211730Z_sandbox/`,
Ryzen 7 7730U, 16 núcleos, Linux 7.0.0-56-generic, `gcc 15.2.0`,
`rustc 1.97.1`, `cmake 3.31.8` vendored, `ninja 1.11.1`):

- **Validez de datos:** `environment.json`, `summary.json` y `raw.json` son
  JSON válido; **49/49 series**, **0 anomalías** (0 omisiones, 0 fallos, 0
  `stdout_mismatch`, 0 truncamientos, 0 UTF-8 inválido, 0 muestras RSS
  enmascaradas). Piso `parent_maxrss_kib` de `rss-run`: `1532–1536 KiB`.
- **Prueba de aislamiento RSS (desde un padre Python de 20 MiB):**
  - Sin `rss-run` (`fork`/`vfork`/`posix_spawn` en C con padre de 20 MiB):
    `20876–21988 KiB` para `mqjs` y `negu`.
  - Con `rss-run`: `parent_maxrss_kib=1536 KiB`, `maxrss_kib=2020 KiB` en
    `mqjs --memory-limit 64M startup.js`.
- **Tamaño CLI y secciones (`text+data+bss`):**
  - `mquickjs`: `895 KiB` (`-Os -g`) → **`387 KiB`** archivo / **`359 KiB`**
    secciones (`-O3 -DNDEBUG`, solo `libc.so.6`).
  - `negu`: `500 KiB` archivo / `390 KiB` secciones (`libgcc_s.so.1`,
    `libc.so.6`).
  - `quickjs-ng`: `1456 KiB` archivo / `1356 KiB` secciones (`qjs-bcrun`:
    `1419 KiB`, `libqjs.a`: `1623 KiB`, `libqjs-libc.a`: `124 KiB`;
    `libm.so.6`, `libc.so.6`).
  - `hermes` (`gcc-13`, `-O3 -DNDEBUG`, `Intl=OFF`): `7579 KiB` archivo /
    `6588 KiB` secciones (`hermesc`: `4649 KiB`; enlaza `libicuuc.so.74`,
    `libicui18n.so.74`, `libicudata.so.74`, `libstdc++.so.6`, `libm.so.6`,
    `libgcc_s.so.1`, `libc.so.6`).
- **Arranque y RSS real (mediana, `n = 30`):**
  - `mquickjs/startup`: `875.4 µs` (`±65.8 µs`), `1.96 MiB` (bytecode:
    `862.1 µs`, `1.95 MiB`).
  - `negu/negu-suma`: `1.03 ms` (`±54.1 µs`), `2.20 MiB`.
  - `quickjs-ng/startup`: `1.43 ms` (`±102.4 µs`), `3.35 MiB` (bytecode:
    `1.21 ms`, `3.26 MiB`).
  - `hermes/startup`: `4.29 ms` (`±462.4 µs`), `11.47 MiB` (bytecode:
    `3.72 ms`, `9.16 MiB`).
- **Impacto de `-O3`, `--memory-limit 64M` y cargas corregidas (mediana):**
  - `mquickjs/object-shapes` (antes OOM): pasa en `49.79 ms` fuente /
    `50.94 ms` bytecode (`32.58 / 32.44 MiB`), checksum `997796927:200000`.
  - `mquickjs/arithmetic-loop`: `406.85 ms` (`-Os`) → `255.05 ms` (`-O3`).
  - `mquickjs/array-ops` (sort numérico): `385.91 ms` (`25.53 MiB`);
    `quickjs-ng`: `326.45 ms` (`26.20 MiB`); `hermes`: `668.30 ms`
    (`20.35 MiB`).
  - `mquickjs/string-build` con techo `64M`: `1.368 s` / `65.81 MiB` RSS
    (frente a `732.31 ms` / `17.56 MiB` con el techo de `16 MiB`: al crecer
    el presupuesto, su asignador difiere compactaciones y expande el heap
    hasta el límite).
  - `hermes/app-bundle@hbc` marginal sobre `startup@hbc`: `+237.5 µs` con
    `stdev(startup) = 441.7 µs` → correctamente marcado `dentro del ruido`.
- **Artefactos de bytecode sin rutas absolutas (`app-bundle`, `60280 B`):**
  - `hermes`: `43663 B` (`0.72×`, compilación `31.53 ms`).
  - `quickjs-ng`: `53671 B` (`0.89×`, compilación `7.44 ms`).
  - `mquickjs`: `160640 B` (`2.66×`, compilación `16.71 ms`).
  - `quickjs-ng/startup@bc`: `85 B` (antes `161 B` con ruta absoluta).

## Consecuencias

- Más fácil: confiar en el RSS de motores ligeros, detectar enmascaramientos
  o divergencias silenciosas, auditar librerías enlazadas y mantener cero
  dependencias externas y cero `unsafe` en todo el workspace Rust.
- Más difícil: `negu-lab` requiere `gcc`, `size` y `ldd` (disponibles en
  Linux estándar); `mquickjs` necesita un `make clean` automático cuando se
  cambian banderas; y los resultados previos a ADR-0004 no son directamente
  comparables en `array-ops`, `object-shapes` ni en RSS `< 2.7 MiB`.
- Pendiente para fases siguientes: arnés de medición *in-process* (para
  aislar `load+eval` sin ruido de spawn), PSS/memoria privada sucia y
  memoria incremental multi-instancia (sección 21), y cargas con `JSON`,
  `RegExp`, excepciones y promesas/microtasks (sección 22).
