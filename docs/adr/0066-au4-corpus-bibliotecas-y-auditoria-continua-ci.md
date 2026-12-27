# ADR-0066: corpus independiente de bibliotecas reales y auditoría continua en CI (AU4)

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Auditoría prioritaria (AU4, cierre de la auditoría prioritaria previa a Fase 7)
- **Especificación v4.0:** §§20, 21, 23

## Contexto

El informe externo de auditoría señaló que las bibliotecas compatibles permanecieron estancadas en `12` pese a una mejora en Test262, sin adjuntar manifiesto, denominador ni revisiones exactas. Para medir progreso real de forma reproducible sin atribuir cifras históricas sin respaldo, es necesario:

1. Fijar una colección independiente de bibliotecas JavaScript puras (sin APIs de Node.js ni DOM en el núcleo) por versión, licencia, URL, integridad SHA-256, formato y función representativa de humo (`smoke_js`).
2. Separar análisis/compilación, carga/inicialización y ejecución comprobada frente a `quickjs-ng v0.19.0`.
3. Integrar comprobaciones rápidas (`AU1`, casos cortos de `AU2`, `AU3` y selección rápida de bibliotecas) en cada cambio de CI y un job periódico/manual (`verify-long-audit`) para el corpus completo y las pruebas de larga duración.

## Opciones consideradas

### Opción A: incluir el código fuente de las bibliotecas npm directamente en git

- Infla el repositorio con artefactos de terceros y mezcla licencias externas.
- Descartada.

### Opción B: manifiesto fijado por SHA-256 (`tests/libraries/manifest.json`) con descarga verificada en caché y `vendor/` ignorado

- Se ignora `tests/libraries/vendor/` en `.gitignore`.
- `tests/libraries/setup.py` (con soporte `--fast`) descarga únicamente bajo demanda y exige coincidencia exacta `tarball_sha256` + extracción segura `filter="data"`.
- `tests/libraries/run_libraries.py` separa `compile`, `load` y `exec`, compara salida byte a byte contra `quickjs-ng v0.19.0` (o contra `expected_stdout` verificado con `--no-qjs` en la selección rápida de CI), y soporta `--require-all-qjs`, `--require-all-pass` y `--min-passed <N>`.
- `.github/workflows/ci.yml`:
  - `verify-linux`: ejecuta `audit_au1`, `audit_au3`, casos cortos de `audit_au2`, `cli_promises` y la selección rápida de `6` bibliotecas (`--fast --no-qjs --require-all-pass`).
  - `verify-long-audit` (`schedule` semanal `0 4 * * 1` y `workflow_dispatch`, `timeout-minutes: 45`, `CARGO_BUILD_JOBS=1`): ejecuta `audit_au2` completo (3×100k `await` en `64 MiB` + 100k en `256 MiB`), `cli_promises` (ráfaga `5 000`), `audit_au3` completo y las `17` bibliotecas contra `quickjs-ng v0.19.0` con `--require-all-qjs --min-passed 13`.

## Decisión

Se adopta la **Opción B**. Las cifras de Test262 por característica, bibliotecas funcionales sobre el total fijado (`N/17`) y estabilidad de larga duración se publican siempre por separado.

## Evidencia

- **Comparativa antes (`benchmarks/results/a1-baseline-9cbfc31/libraries-before.json`) y después (`benchmarks/results/au4-after/libraries-after.json`), `17` bibliotecas activas (`qjs v0.19.0` válido en `17/17`, `negu --tier t1`):**
  - Antes (`9cbfc31`): **`13/17`** (`mitt`, `ms`, `fast-deep-equal`, `dlv`, `dset`, `klona`, `mustache`, `lz-string`, `underscore`, `marked`, `expr-eval`, `js-yaml`, `papaparse`).
  - Después (`d20f534`): **`13/17`**, **0 pérdidas** y **0 ganancias**.
  - `ini@1.3.8` pasa de `"fast": true` a `"fast": false` en `manifest.json` hasta corregir su fallo; la selección rápida determinista (`--fast`) queda en **`6/6`** (`mitt`, `ms`, `fast-deep-equal`, `dlv`, `dset`, `klona`) con `expected_stdout` contrastado contra `qjs v0.19.0`.
- **Detalle de los `4` fallos restantes (con causa identificada y etapa de destino):**

| Biblioteca | Versión | Fase de fallo | Categoría | Diagnóstico mínimo / etapa |
|---|---|---|---|---|
| `dayjs` | `1.11.13` | `output_mismatch` | `host_capability` (zona horaria) | `qjs` local (`TZ` del equipo) produce `2026 17`; `TZ=UTC qjs` produce `2026 18`, idéntico a `negu` (`Date` `#![no_std]` es UTC-0 por diseño, `AGENTS.md §2`). No es defecto de ejecución (`14/17` en UTC). |
| `ini` | `1.3.8` | `exec` | `engine_bug:runtime` | `RegExp.prototype.replace` / escape produce clave corrupta `".\u0002.L.I.T.E.R.A.L.\\.1..."`, causando `TypeError` al leer `parsed.sec.b`. Etapa **H/I**. |
| `big.js` | `6.2.2` | `exec` | `engine_bug:runtime` | `TypeError: error de tipo en tiempo de ejecución.` (sin mensaje JS atrapable) al ejecutar `new lib('0.1').plus('0.2').toString()`. Etapa **H/I**. |
| `decimal.js` | `10.4.3` | `load` | `engine_bug:runtime` | `TypeError: error de tipo en tiempo de ejecución.` durante la inicialización del módulo (además de `SyntaxError` al truncar en `1 200` líneas). Etapa **H/I**. |

- **Verificación de CI y scripts:** validación YAML de `.github/workflows/ci.yml`, `python3 tests/libraries/setup.py --fast`, `python3 tests/libraries/run_libraries.py --fast --no-qjs --require-all-pass --negu ./target/release/negu --tier t1` (`6/6`) y las 5 puertas de `AGENTS.md §6`.

## Consecuencias

- La colección de `17` bibliotecas es reproducible en cualquier máquina mediante SHA-256 sin ensuciar git.
- Cualquier regresión en las `6` bibliotecas rápidas o en `AU1`/`AU2` corto/`AU3` bloquea inmediatamente `verify-linux`, y el job semanal/manual protege el conjunto completo (`>= 13/17`), `100k await` y ráfagas de `5 000` promesas.
- Quedan visibles y clasificados los tres fallos reales restantes (`ini`, `big.js`, `decimal.js`) y la diferencia de zona horaria UTC-0 de `dayjs` para su seguimiento en H/I y la revisión L.
