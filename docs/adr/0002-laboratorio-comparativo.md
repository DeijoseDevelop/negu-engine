# ADR-0002: Laboratorio comparativo reproducible implementado en Rust

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 0 (puerta de salida)
- **Especificación v4.0:** secciones 21, 22, 24

## Contexto

La puerta de salida de la Fase 0 exige un "laboratorio comparativo
reproducible con QuickJS-ng, Hermes y referencias fijadas". La especificación
(sección 21) fija el protocolo: commit exacto, versión del compilador,
banderas, CPU y SO publicados; mediana, dispersión, p95/p99 y datos crudos;
fuente contra fuente y precompilado contra precompilado; nunca cifras
agregadas que mezclen arquitecturas.

Tres decisiones de fondo: lenguaje del harness, procedencia de los binarios
de referencia y alcance de motores/métricas de la primera línea base.

## Opciones consideradas

### Lenguaje del harness

**A. Rust (adoptada).** Crate dev-only `negu-lab` en `benchmarks/lab/`.
Dogfooding coherente con la identidad del proyecto; el laboratorio queda
cubierto por el mismo toolchain fijado en CI en lugar de introducir una
segunda dependencia de versión (Python 3.11+) que el protocolo no controla;
el protocolo de datos queda tipado. Coste técnico real: `std` no expone
`wait4`/`rusage`, imprescindibles para medir el pico de RSS por proceso
hijo, así que se acepta **una dependencia dev-only, `libc`** (mantenida por
el proyecto Rust), con el `unsafe` aislado en una sola función de
`measure.rs`. El motor sigue teniendo **cero dependencias**: `negu-lab` no
es dependencia de ningún crate del motor y no forma parte de
`default-members`. Para no arrastrar serde/toml, el JSON de salida se emite
manualmente (documentos de estructura fija) y el manifiesto se parsea con
un subconjunto TOML estricto y verificado por tests.

**B. Python (descartada tras validar prototipo).** Se implementó primero un
prototipo en Python (~440 líneas, stdlib pura) que validó la metodología
end-to-end. Funcionaba, pero contradice la identidad del proyecto y añade
una dependencia de versión de runtime no controlada por el protocolo.
Se eliminó tras la reescritura; la metodología validada se conservó.

**C. Bash/hyperfine (descartada).** Estadística y JSON frágiles; dependencia
externa adicional sin control de versiones fino.

### Procedencia de los binarios de referencia

**A. Compilar desde fuente con commits fijados (adoptada).** El protocolo
exige publicar banderas de optimización y versión del compilador; binarios
precompilados de terceros tendrían flags desconocidos, invalidando la
reproducibilidad. Se clona con `--depth 1` por tag/commit y se compila con
CMake Release (`-O3 -DNDEBUG`) documentado. Para commits (mquickjs), el
setup verifica que HEAD coincide con la referencia fijada y falla en voz
alta si el upstream se movió — la guardia de reproducibilidad.

Complementos decididos durante la implementación:

1. **Provenance híbrido con importación prebuilt.** Compilar Hermes desde
   fuente saturó la estación de trabajo de desarrollo (C++ pesado, ~30+ min
   a máximo paralelismo). La especificación exige publicar commit exacto,
   compilador y banderas — no exige que la compilación ocurra en la misma
   máquina que mide. Por tanto se adopta el modo `build = "prebuilt"`:
   el binario se importa de un build externo y `vendor/<motor>/PROVENANCE.txt`
   captura commit exacto, compilador, flags y configuración extraídos del
   CMakeCache del build original, embebiéndose en `environment.json` de
   cada corrida. La compilación desde fuente sigue siendo la vía canónica
   para CI dedicado. Hermes pasa a referenciar el linaje Static Hermes
   (commit `2d30846`, rama `static_h`, gcc-13, `-O3 -DNDEBUG`, Intl OFF) —
   decisión pragmática documentada, no una preferencia arquitectónica sobre
   hermes clásico; cuando exista CI dedicado se evaluará fijar la release
   clásica v0.13.0 en su lugar. Motores baratos de compilar (QuickJS-ng,
   MicroQuickJS — C puro, ~2 min) se siguen compilando desde fuente,
   ahora con `nice -n 19` y paralelismo limitado a la mitad de núcleos
   (`NEGU_LAB_JOBS` para forzar otro valor), porque el laboratorio corre
   en estaciones en uso, no en runners dedicados.
2. **Cmake vendored.** Hermes v0.13.0 invoca `cmake_policy(SET CMP0026 OLD)`
   — comportamiento eliminado en cmake 4.x, y la vía oficial
   `CMAKE_POLICY_VERSION_MINIMUM` no lo rehabilita. En lugar de parchear las
   fuentes ajenas fijadas, el laboratorio descarga un **cmake 3.31.8
   vendored verificado por SHA-256** en `vendor/tools/` y lo usa para TODOS
   los builds cmake, de modo que la versión del generador de build tampoco
   depende del host.

**B. Binarios de releases (descartada).** Rápido pero opaco; solo
admisible como documentación complementaria, nunca como línea base.

### Alcance de la primera línea base

**Adoptado:** QuickJS-ng v0.19.0 y Hermes v0.13.0 (exigidos por la puerta
de Fase 0) más MicroQuickJS @7dbcb77 y el propio Negu como sujeto. Métricas:
tamaño de binarios/artefactos, arranque en frío (primera corrida con caché
de disco fría + mediana en caliente), tiempo de pared por carga y pico de
RSS vía `wait4`. Validación de equivalencia: la salida estándar de cada
carga debe ser idéntica entre motores y entre corridas; las divergencias se
registran. **Pospuesto con causa:** V8/JSC/SpiderMonkey (coste de build
desmedido para la puerta de Fase 0; la estructura declarativa de
`engines.toml` los admite después), Boa, PSS/memoria privada sucia (exige
sondeo de smaps en cargas largas), consumo energético y la dimensión
precompilado (Hermes `-emit-binary` está previsto en el manifiesto, sin
implementar).

## Decisión

1. `negu-lab` en Rust con una dependencia (`libc`), unsafe aislado y
   justificado, verificado por clippy/tests como el resto del workspace.
2. Referencias fijadas en `benchmarks/engines.toml`; cambiar una versión
   exige regenerar la línea base completa y citarlo en el reporte.
3. Compilación desde fuente en `benchmarks/vendor/` (ignorado por git);
   resultados crudos en `benchmarks/results/` (ignorados por git, como
   manda AGENTS.md).
4. Negu participa solo en arranque en frío y tamaño binario con la carga
   `negu-suma`; el reporte advierte explícitamente que no es comparable
   con las cargas ECMAScript generales — la comparación real empieza
   cuando exista el frontend (Fase 3).
5. El CI no ejecuta el laboratorio (coste de build de Hermes); la línea
   base se genera bajo demanda con `negu-lab setup && negu-lab measure`.

## Evidencia

Primera línea base generada en `benchmarks/results/` (datos crudos en
`raw.json`, entorno completo en `environment.json`). Las mediciones de
humo del harness: arranque de Negu release ~0,8 ms de mediana con pico
RSS de ~2,7 MiB en el host de desarrollo (AMD Ryzen 7 7730U, kernel Linux
7.0, gcc 15.2, rustc 1.97.1) — cifras de validación del harness, no de
comparación de motores. Nota metodológica confirmada empíricamente: el
binario debug de Negu mostraba ~21 MiB de RSS frente a ~2,7 MiB en
release, lo que refuerza la exigencia del protocolo de fijar y publicar
las banderas de compilación.

## Consecuencias

- Más fácil: añadir motores es declarativo (una entrada en engines.toml);
  las Fases 1–3 heredan el arnés para la decisión de ISA, el formato .nbc
  y las pruebas diferenciales; la guardia de commit evita comparaciones
  con referencias movidas silenciosamente.
- Más difícil: compilar Hermes desde fuente cuesta decenas de minutos por
  máquina nueva; el parser del manifiesto es deliberadamente estricto y
  rechazará sintaxis TOML fuera del subconjunto usado.
- Riesgo asumido y documentado: la medición de RSS usa `ru_maxrss` del
  proceso completo, así que las cifras de memoria incluyen el arranque del
  runtime de cada motor, no solo el heap de la carga — es la métrica
  correcta para comparar coste total de proceso, pero no descompone.
