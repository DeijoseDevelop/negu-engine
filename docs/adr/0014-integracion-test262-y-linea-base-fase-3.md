# ADR-0014: Suite inicial Test262, verificación diferencial y línea base de Fase 3

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 3
- **Especificación v4.0:** secciones 21, 22, 23 y 24

## Contexto

Con el formato `.nbc` verificable (`ADR-0011`), el frontend ECMAScript
(`ADR-0012`) y la VM T0 con closures, excepciones y builtins de capa 1
(`ADR-0013`), la puerta de salida de la Fase 3 requiere: (1) una suite
reproducible de conformidad Test262 sin *cherry-picking*, (2) pruebas
diferenciales fuente vs. `.nbc` y (3) la habilitación de Negu en el
laboratorio comparativo (`negu-lab`) sobre las cargas reales.

## Opciones consideradas

### Opción A: corredor `negu-test262` propio sin dependencias + suite diferencial local (adoptada)

- `conformance/test262-runner` (miembro del workspace, cero dependencias
  externas, cero `unsafe`) clona `tc39/test262` en
  `conformance/vendor/test262/` (ignorado en git), parsea frontmatter YAML,
  ejecuta directorios completos listados en `conformance/test262.toml` y
  captura pánicos para reportar `passed / failed / skipped / crashed`.
- `crates/negu-engine/tests/phase3_conformance.rs` corre sin red en CI
  verificando equivalencia diferencial fuente vs. `.nbc`, errores de motor no
  capturables (`BudgetExceeded`, `OutOfMemory`), límite de pila
  (`StackOverflow`) y salida exacta de las 8 cargas de `benchmarks/workloads/`.

### Opción B: depender de runners externos en Node.js/Python

- Introduce herramientas externas y dificulta reproducir las pruebas dentro
  del propio workspace Rust (`AGENTS.md` §3.7).

## Decisión

Se adopta la **Opción A**:

- Los directorios de `conformance/test262.toml` (`language/*` base y
  `built-ins/*` capa 1) se ejecutan completos; solo se omiten pruebas con
  etiquetas `features:` explícitamente fuera de Fase 3 (`BigInt`, `Symbol`,
  `Proxy`, `Reflect`, `Map`, `Set`, `Promise`, `async`, `generators`, `Intl`,
  buffers tipados y campos privados).
- Se habilita `[engines.negu]` en `benchmarks/engines.toml` y
  `benchmarks/lab/src/main.rs` con `capabilities = ["print", "json", "es6"]`
  para ambas dimensiones: fuente y `.nbc` verificado.
- La CI (`.github/workflows/ci.yml`) ejecuta además `verifier_fuzz` y un
  roundtrip completo `negu build` → `negu inspect` → `negu run` sobre
  `benchmarks/workloads/closures.js`.

## Evidencia

Mediciones locales reales obtenidas en esta máquina (`rustc 1.97.1`, Linux
x86-64, release):

- **Equivalencia diferencial y oráculo QuickJS-ng (`phase3_conformance.rs`):**
  - `startup.js` → `3` (`.nbc`: `326 B`)
  - `arithmetic-loop.js` → `20000000` (`.nbc`: `466 B`)
  - `fibonacci.js` → `317811` (`.nbc`: `462 B`)
  - `closures.js` → `3001579` (`.nbc`: `979 B`)
  - `object-shapes.js` → `997796927:200000` (`.nbc`: `816 B`)
  - `array-ops.js` → `62499028:0:250:500000` (`.nbc`: `849 B`)
  - `string-build.js` → `200000:201045` (`.nbc`: `694 B`)
  - `app-bundle.js` → `426718` (`.nbc`: `90 KiB`, 80 módulos)
  - Las 8/8 salidas coinciden exactamente con QuickJS-ng (`v0.19.0`) tanto
    ejecutando desde fuente como desde `.nbc` verificado.
- **Tamaño binario (`size target/release/negu`):**
  `text=1016342`, `data=32528`, `bss=1698`, `dec=1050568` (~1.00 MiB, incluye
  frontend, `.nbc`, GC, builtins capa 1 y VM T0; **0** deps externas, **0**
  `unsafe`).
- **Corrida completa de `tc39/test262`:** infraestructura lista
  (`negu-test262 setup` / `negu-test262 run --json conformance/results/fase3_baseline.json`);
  pendiente de ejecución con red en un entorno con acceso a GitHub. No se
  afirma conformidad Test262 hasta publicar esa corrida.

## Consecuencias

- Se cierra la puerta de implementación de Fase 3 y el motor ejecuta cargas
  ECMAScript reales en T0 sobre `.nbc` verificado.
- La comparación comparativa completa en `negu-lab` y la publicación de la
  tabla desglosada de `tc39/test262` quedan listas para ejecutarse en un
  único comando reproducible.
- El siguiente paso natural es la **Fase 4** (ABI C estable `negu.h`/`libnegu`,
  matriz de distribución P0 y `negu benchmark`).
