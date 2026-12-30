# ADR-0114: Ampliar el laboratorio con IC simultáneos, sondas de heap y suites de AG

- **Estado:** propuesto
- **Fecha:** 2026-12-30
- **Fase del roadmap:** 7, AG
- **Especificación v4.0:** §§21–22

## Contexto

El [plan maestro AG–AQ](../plan-maestro-negu-ventaja-por-perfil.md) exige
acreditar ventajas en tiempo, trabajo/s, arranque, RSS, heap y memoria
incremental por instancia frente a cada competidor, antes de modificar la VM.
El laboratorio heredado de [ADR-0097](0097-ensayos-emparejados-negu-lab.md)
presentaba cuatro carencias concretas:

1. `negu-lab paired` corregía por Bonferroni únicamente el tiempo de pared y
   truncaba el remuestreo de RSS a 2 000 iteraciones sin detectar pares
   enmascarados por `parent_maxrss_kib`.
2. `environment.json` no registraba el hash del cargador real (`qjs-bcrun`,
   `xs-bcrun`, `minimal_host`), del compilador de bytecode (`qjsc`, `hermesc`,
   `xsc`, `jerry-snapshot`, `negu`) ni el `PROVENANCE.txt` de Hermes.
3. No existían sondas equivalentes de fases, bytes exactos ni multi-instancia
   para motores externos (QuickJS-ng), ni una suite de programas persistentes
   sin E/S en la ruta caliente, ni aplicaciones selladas para la certificación
   independiente (`AQ`).
4. Faltaban adaptadores precompilados para Moddable XS (`.xsb`) y JerryScript
   (`.snap`), así como controles separados JIT / sin-JIT para JavaScriptCore y
   V8 (vía Node).

## Opciones consideradas

### Opción A: mantener `negu-lab` actual y medir con scripts aislados

- Evita ampliar `benchmarks/lab/` y `benchmarks/loaders/`.
- Deja el cálculo de IC simultáneos, la detección de RSS enmascarado y los
  hashes de cargadores fuera del binario verificable del laboratorio, impidiendo
  recalcular informes de manera auditable.

### Opción B: ampliar `negu-lab`, sondas C mínimas y suites versionadas (cero deps, cero `unsafe` en Rust)

- Generaliza `benchmarks/lab/src/paired.rs` con `MetricDirection`
  (`LowerIsBetter` / `HigherIsBetter`), `MetricComparison`,
  `effective_bootstrap` (`máx(10 000, 1 000 · m)` para asegurar ≥ 25 muestras
  por cola corregida), protección estricta ante denominadores cero, detección
  `masked_by_launcher` en RSS, `BinaryKind::Raw` para `minimal_host`,
  `--negu-compiler`, trazabilidad completa en `environment.json` y los
  subcomandos `analyze-pairs` y `verify-af`.
- Añade `empty-bin.c`, `empty_host.rs`, `poll_jobs` en `minimal_host.rs` y
  calibración `--calibrate` en `phase_bench.rs` y `qjs-phase-bench.c`
  (`QjsMemTracker` sobre `JSMallocFunctions` con cabecera de 16 B alineada),
  además de `qjs-multi-instance.c` (`separate` y `shared-rt`) y extensión de
  `multi_instance.rs` a Nano/Core/Full.
- Incorpora 4 programas persistentes de desarrollo y 3 controles en
  `benchmarks/workloads/persistent/` con arneses simétricos sin E/S
  (`persistent_bench.rs` y `qjs-persistent-bench.c`).
- Sella 4 aplicaciones ES5 independientes en `benchmarks/heldout/` con
  `validate_heldout_compat.py` (comprobación estricta de código de salida y
  oráculo, sin medir ni imprimir tiempos, RSS ni heap antes de `AQ`).
- Añade adaptadores AG6:
  - Moddable XS precompilado (`xsc` compilado con `mx32bitID=1` y
    `mxKeysGarbageCollection=1` para paridad exacta `17.9.3` con `xst.h`, más
    cargador `xs-bcrun.c` sin parser).
  - JerryScript `v3.0.0` (`50200152feb724a74a5f64e44d7885151537cfad`,
    Apache-2.0, `JERRY_CPOINTER_32_BIT=ON`, `JERRY_GLOBAL_HEAP_SIZE=65536`,
    `-Wno-unterminated-string-initialization` para GCC 15, snapshots `.snap`).
  - JavaScriptCore (`libjavascriptcoregtk-4.1` `2.52.6`, `jsc-run.c` en modos
    JIT y `--jitless`).
  - V8 vía Node (`node 26.14.0` / `V8 14.6.202.34-node.58`, `v8-node-run.c` +
    `v8-node-preload.cjs` en modos JIT y `--jitless`, advirtiendo que incluye
    arranque de Node; `d8` standalone y SpiderMonkey quedan sin evidencia).

## Decisión

Adoptar la Opción B sin modificar ningún crate del núcleo del motor
(`negu-runtime`, `negu-gc`, `negu-bytecode`, `negu-builtins`, `negu-vm`,
`negu-compiler`, `negu-cli` ni `crates/negu-engine/src/`). Mantener el
workspace con cero dependencias externas y `unsafe_code = "deny"`; el código C
de medición permanece confinado en `benchmarks/loaders/`.

## Evidencia

- `negu-lab verify-af`: `23` corridas y `173` cargas válidas de `AF`
  recalculadas desde `paired_raw.json` con `0` discrepancias respecto a
  `paired_summary.json`.
- Calibración determinista de la sonda de bytes (`A=262 144`, `B=524 288`,
  `C=1 048 576`, libera `B` + GC, `D=2 097 152`; pico teórico neto
  `3 407 872 B`):
  - Negu Core y Full (`phase_bench --calibrate`): `3 408 216 B`, error
    relativo **`0,010 %`** (`≤ 1,0 %`, `pass: true`).
  - QuickJS-ng (`qjs-phase-bench --calibrate`): traza directa `0,000 %`
    (`0 B` fugados tras liberar); traza JS `ArrayBuffer` `3 416 056 B`, error
    relativo **`0,240 %`** (`≤ 1,0 %`, `pass: true`, `corrupt_count: 0`).
- Validación cruzada de salidas:
  - XS `.xsb`, JSC JIT/`--jitless` y V8-Node JIT/`--jitless`: `16/16` cargas
    (10 base + 6 extendidas) idénticas a `quickjs-ng`.
  - JerryScript `v3.0.0` `.snap`: `16/16` cargas idénticas a `quickjs-ng`.
  - Suite persistente `AG4` (`benchmarks/workloads/persistent/manifest.json`):
    `7/7` oráculos idénticos entre Core T1, Core T0, Full T1 y QuickJS-ng
    (`6/6` en Nano y rechazo limpio de `ctrl-promises-batch.js`).
  - Suite sellada `AG5` (`benchmarks/heldout/manifest.json`): `4/4` aplicaciones
    con `16/16` destinos compatibles verificados por `validate_heldout_compat.py`
    (sin medición de tiempos ni memoria).

## Consecuencias

- Permite ejecutar la campaña `AG1`–`AG7` sobre un árbol limpio con trazabilidad
  completa de cargadores, compiladores, imágenes, sondas calibradas e IC
  simultáneos para todas las métricas.
- Mantiene selladas las cuatro aplicaciones de `AG5` hasta `AQ`.
- Deja explícitamente como `sin evidencia` a `d8` standalone y SpiderMonkey
  (`libmozjs-140-0` instalado sin shell `js` ni cabeceras `-dev`).
- Sin impacto en tamaño binario, ABI ni semántica de Nano, Core, Full o
  Performance.
