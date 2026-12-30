# Laboratorio comparativo — Fase 0

Implementa el protocolo de las secciones 21–22 de la especificación v4.0.
Las decisiones arquitectónicas completas están en
`docs/adr/0002-laboratorio-comparativo.md` (harness),
`docs/adr/0003-dimension-bytecode-del-laboratorio.md` (doble dimensión) y
`docs/adr/0004-correcciones-metodologicas-del-laboratorio.md` (RSS vía
`rss-run`, paridad de banderas, `size`/`ldd`, límite de memoria de MicroQuickJS
y validación cruzada estricta).

## Doble dimensión: fuente y precompilado

Cada carga se mide dos veces por motor: **fuente contra fuente** (series
sin sufijo) y **precompilado contra precompilado** (series `@hbc`/`@bc`).
La compilación a bytecode se mide aparte y ocurre en tiempo de build, como
en producción. Los pipelines por motor:

| Motor | Compilador | Ejecución del bytecode |
|---|---|---|
| hermes | `hermesc -emit-binary -O` | `hermes x.hbc` (directo) |
| quickjs-ng | `qjsc -b -s` | `qjs-bcrun` — cargador mínimo sobre `libqjs.a` (el CLI `qjs` no ejecuta `.bc` crudo; ver ADR-0003) |
| mquickjs | `mqjs -o x.bc` | `mqjs --memory-limit 64M -b x.bc` |

Las cargas están escritas en el subconjunto ES5-compatible común para que
todos los motores reciban exactamente la misma entrada (ADR-0003, opción 4).
`app-bundle` (60 KiB, 80 módulos estilo framework) es la carga sintética de
arranque dominado por parseo — donde la dimensión bytecode importa.
`array-ops` usa comparador numérico (`function (x, y) { return x - y; }`) y
`object-shapes` acumula un checksum no nulo (ADR-0004).
`richards.js` (BSD-3-Clause) y `deltablue.js` (GPL-2.0-or-later) provienen de
`chromium/octane` (`570ad1ccfe86e3eecba0636c8f932ac08edec517`) con un arnés
standalone de 100 iteraciones y salida determinista; viven exclusivamente en
`benchmarks/workloads/` y no forman parte del motor ni se enlazan con `libnegu`.

## Reproducir la línea base

Requisitos: Rust estable, cmake, ninja, gcc, git (todo disponible en CI de
Linux; en máquina local verificar `ninja` en PATH).

```sh
cargo build --release -p negu-lab

# 1. Clonar y compilar los motores fijados (primera vez: lento por Hermes)
./target/release/negu-lab setup

# 2. Medir (arranque en frío + cargas; escribe en results/<fecha>_<host>/)
./target/release/negu-lab measure
```

Subconjunto de motores: `negu-lab measure quickjs-ng negu`.

Las compilaciones corren con `nice -n 19` y la mitad de núcleos (forzar con
`NEGU_LAB_JOBS=N`), pensadas para estaciones de trabajo en uso.

## Importar Hermes precompilado

Hermes (`build = "prebuilt"`) no se compila aquí: su build de C++ excede lo
razonable en una estación ligera. Para importarlo desde un build existente:

```sh
mkdir -p benchmarks/vendor/hermes/build/bin
cp <build-externo>/bin/hermes <build-externo>/bin/hermesc \
   benchmarks/vendor/hermes/build/bin/
# Registrar commit, origen y flags del CMakeCache original:
#   benchmarks/vendor/hermes/PROVENANCE.txt (ver ADR-0002)
```

El `PROVENANCE.txt` exige la línea `commit: <sha>` y debe incluir compilador
y flags del build original; su contenido se embebe en `environment.json` de
cada corrida. Sin provenance no hay medición — es la guardia del protocolo.

## Estructura

- `engines.toml` — referencias fijadas (commit/tag exacto). Cambiar una
  versión exige regenerar la línea base completa y citar el cambio.
- `workloads/` — cargas ECMAScript con checksum impreso; la salida debe ser
  idéntica entre motores y modos o la comparación no es válida (el reporte
  la verifica automáticamente en «Validación cruzada de salidas»).
- `lab/` — crate dev-only `negu-lab` (cero dependencias externas, cero `unsafe`
  en Rust; delega `wait4`/`rusage` y `CLOCK_MONOTONIC` a `loaders/rss-run.c`
  para evitar la herencia de `hiwater_rss` del proceso padre en Linux).
- `loaders/` — utilidades C de soporte del laboratorio (`qjs-bcrun.c`,
  `rss-run.c`), compiladas con `gcc -O3 -DNDEBUG`.
- `vendor/`, `results/` — artefactos y datos crudos; ignorados por git.

## Lectura de resultados

Cada corrida genera `environment.json` (host, toolchain del host y por motor,
commits, tamaños de archivo y secciones `text/data/bss`, dependencias
dinámicas `ldd`), `raw.json` (cada ejecución individual), `summary.json`
(mediana, `stdev`, dispersión, p95/p99, primera corrida, tiempos de
compilación, tamaños de artefacto de bytecode, conteo de muestras RSS
enmascaradas y `_omitted`) y `report.md`. Nunca publicar medias sin dispersión
ni mezclar arquitecturas —ni modos fuente/precompilado— en una cifra agregada.
La tabla de coste marginal sobre `startup` no trunca negativos: los valores
negativos o dentro del `stdev` de `startup` se marcan como ruido.

## Controles de promoción

La selección experimental de [ADR-0085](../docs/adr/0085-controles-de-promocion.md) se ejecuta desde la raíz, con los motores de referencia ya preparados.

```sh
scripts/limit-load.sh cargo build --release --locked -p negu-lab
scripts/limit-load.sh target/release/negu-lab measure --suite promotion --tier t1 negu quickjs-ng
```

| Carga | Condición observada | Salida |
|---|---|---|
| cold-call | Una entrada a addOne | 42 |
| tiny-calls | 100 000 entradas con enteros | 100000 |
| type-switch | 10 000 enteros seguidos de 90 000 entradas alternadas | 55000&#124;45000 |
| arithmetic-loop | Un bucle de nivel superior, sin OSR | 20000000 |
| arithmetic-calls | 10 000 llamadas de 1 000 iteraciones | 20000000 |
| fibonacci | Recursión | 317811 |
| app-bundle | Aplicación sintética | 426718 |

La corrida local `20261228T141220Z` sobre `62db36f` con cambios de P5 usó Linux x86-64, un trabajador, el 75 % de un núcleo, 2 GiB de presión y 3 GiB máximos sin swap. Negu T1 y QuickJS-ng v0.19.0 coincidieron en siete cargas, por fuente y bytecode, con diez muestras por serie. Los 28 grupos se verificaron sin fallos ni discrepancias. Los datos crudos, entorno y resumen están en el directorio correspondiente de `benchmarks/results/`. Esta comparación verifica controles. La política de promoción y su rentabilidad requieren medir T2 por separado.

## Coste y amortización de T2

[ADR-0087 propuesto](../docs/adr/0087-coste-y-amortizacion-t2.md) y [resultados de Linux x86-64](p-cost-linux-x64.md). Desde la raíz, con Python 3, GNU time y la cadena LLVM del backend AOT disponibles, ejecutar en serie.

```sh
scripts/limit-load.sh cargo build --locked --offline --release -p negu-lab
scripts/limit-load.sh cargo build --locked --offline --release --manifest-path backends/negu-jit/Cargo.toml --example cost
scripts/limit-load.sh cargo build --locked --offline --release --manifest-path backends/negu-aot/Cargo.toml
scripts/limit-load.sh target/release/negu-lab promotion-cost
```

El comando imprime el directorio de campaña. Allí quedan los CSV, RSS, entorno, resultados AOT, curvas completas, summary.json y report.md. Para recalcular los agregados sin repetir la medición, pasar ese directorio a `scripts/limit-load.sh python3 -B benchmarks/experiments/p-cost.py`. Las pruebas de cálculo se ejecutan con `scripts/limit-load.sh python3 -B -m unittest discover -s benchmarks/experiments -p test_promotion_report.py`.

## Ensayos emparejados (`negu-lab paired`)

[ADR-0097](../docs/adr/0097-ensayos-emparejados-negu-lab.md) añade el subcomando `paired` para comparar pares independientes con orden AB/BA equilibrado y barajado por semilla, remuestreo de pares completos (IC 95 % e IC simultáneo Bonferroni 99,5 %), validación estricta de `stdout` y soporte de binarios congelados (`bin:<ruta>:{nano,t0,t1}`):

```sh
scripts/limit-load.sh target/release/negu-lab paired \
  --base quickjs-ng --cand bin:target/release/negu:t1 \
  --mode bytecode --suite base --pairs 30 --startup-pairs 100 \
  --seed 0x4e45475541460101 --out-name core-qjs-bc
```

El subcomando admite `--suite base|extended|promotion`, `--workload <nombre>` repetible y genera `environment.json`, `paired_raw.json`, `paired_summary.json` y `paired_report.md` en `benchmarks/results/`. Con [ADR-0114](../docs/adr/0114-ampliacion-laboratorio-y-suites-ag.md) se añaden IC simultáneos Bonferroni también en RSS/heap/throughput/primera respuesta, detección `masked_by_launcher`, `analyze-pairs`, `verify-af`, las sondas AG3 (`phase_bench --calibrate|--noop|--single-shot`, `qjs-phase-bench`, `qjs-multi-instance`), la suite persistente AG4 (`workloads/persistent/`), las 4 aplicaciones selladas AG5 (`heldout/`) y los adaptadores AG6 (Moddable XS `.xsb`, JerryScript `v3.0.0` `.snap`, JSC y V8 vía Node).

## Informes de resultados (AG–AQ, R–AF, piloto Q y colecciones)

- [ah-ak.md](ah-ak.md) — informe consolidado de las etapas `AH`–`AK` (`ADR-0115`–`ADR-0118`): arranque/bootstrap, ropes `Tail` y umbral GC `384 KiB`, despacho/llamadas/capturas inmutables (`reg_top`), rutas rápidas IC/`NEW_OBJ`/`ARRAY_PUSH` y compilador `FxHash` sin copia, campañas S1/S2 frente a AG y rivales, y tabla AK5 de brechas residuales.
- [ag-linea-base.md](ag-linea-base.md) — línea base `AG1`–`AG7` sobre `eeb4165` (`ADR-0114`: reproducción `verify-af`, 56 corridas emparejadas S1/S2 incl. AG6 y `minimal_host`, calibración `≤ 0,25 %`, arranque frío explicado `96,75 %–100,45 %`, multi-instancia `1/10/100`, AG4 persistente, registro sellado AG5 y atribución AG7 con top 3 fuentes de ahorro por perfil).
- [certificacion-perfiles-af.md](certificacion-perfiles-af.md) — certificación final `AF1`–`AF4` sobre `e6958cc` (cargas reservadas, dos sesiones S1/S2, modo fuente, `phase_bench`, `multi_instance`, ABI/SDKs/paquete, AOT LLVM vs. Cranelift y dictamen por perfil; [ADR-0113](../docs/adr/0113-certificacion-comparativa-por-perfil-y-cierre-plan.md)).
- [r-diagnostico.md](r-diagnostico.md) — línea base `R1`–`R6`, atribuciones de tiempo y priorización empírica.
- [etapa2-nucleo-v-s-t-u.md](etapa2-nucleo-v-s-t-u.md) — optimizaciones compartidas `V`, `S`, `T` y `U` (`ADR-0098`–`ADR-0101`).
- [etapa3a-x-aa-w-z-y-ac6.md](etapa3a-x-aa-w-z-y-ac6.md) — `X`, `AA`, `W`, `Z`, `Y` y `AC6` (`ADR-0102`–`ADR-0106`).
- [etapa3b-conformidad-y-corpus.md](etapa3b-conformidad-y-corpus.md) — Test262 (`AC3`, `AC4`, `AC7`) y corpus de 50 bibliotecas (`AC5`; `ADR-0107`–`ADR-0108`).
- [etapa4-ab-ad-ae.md](etapa4-ab-ad-ae.md) — evaluación T2 (`AB`), análisis GC (`AD`) y dictamen Fase 8 (`AE`; `ADR-0110`–`ADR-0112`).
- [colecciones.md](colecciones.md) — `Map`/`Set` ordenados con índice diferido y `groupBy` (`ADR-0109`).
- Piloto nativo T2 por destino: [q-linux-x64.md](q-linux-x64.md), [q-linux-arm64.md](q-linux-arm64.md), [q-windows-x64.md](q-windows-x64.md), [q-windows-arm64.md](q-windows-arm64.md) y [p-cost-linux-x64.md](p-cost-linux-x64.md).
