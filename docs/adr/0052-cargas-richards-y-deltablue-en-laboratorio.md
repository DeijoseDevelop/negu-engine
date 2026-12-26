# ADR-0052: Añadir cargas Richards y DeltaBlue al laboratorio comparativo

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 0 / 5+ (laboratorio comparativo)
- **Especificación v4.0:** secciones 21–22

## Contexto

El laboratorio comparativo `negu-lab` (`ADR-0002`..`ADR-0004`, `ADR-0031`,
`ADR-0051`) medía 8 cargas sintéticas y de arranque (`startup`, `fibonacci`,
`arithmetic-loop`, `string-build`, `array-ops`, `object-shapes`, `closures` y
`app-bundle`). Aunque cubren microbenchmarks útiles y parseo de bundles, la
auditoría externa señaló que faltaban programas ECMAScript clásicos orientados
a objetos —en particular **Richards** y **DeltaBlue** de Octane— para medir
despacho de métodos, polimorfismo, prototipos y resolución incremental de
restricciones en código más cercano a aplicaciones reales.

Sin estas cargas en el propio repositorio no existe una línea base reproducible
dentro de `negu-lab` para evaluar futuras optimizaciones del intérprete T1 ni
para validar que cambios de semántica no degraden rendimiento o RSS en código
orientado a objetos.

## Opciones consideradas

### Opción A: integrar `richards.js` y `deltablue.js` desde `chromium/octane` con arnés standalone

- Descargar ambos scripts desde `chromium/octane` fijando el commit exacto
  (`570ad1ccfe86e3eecba0636c8f932ac08edec517`), conservar intactos sus
  encabezados de copyright/licencia y sustituir únicamente el wrapper
  `BenchmarkSuite` por un bucle fijo de 100 iteraciones con salida determinista.
- Registrarlos en `WORKLOADS` de `benchmarks/lab/src/main.rs` (`8 → 10` cargas,
  `64 → 80` series entre fuente y bytecode en los 4 motores).
- Aislamiento de licencia: `richards.js` es **BSD-3-Clause** y `deltablue.js` es
  **GPL-2.0-or-later**; ambos viven exclusivamente en `benchmarks/workloads/`,
  fuera de los crates del motor, y nunca se enlazan con `libnegu` ni se
  empaquetan en artefactos del motor.
- Coste: ~2 min adicionales en una corrida completa de `negu-lab measure`, sin
  añadir dependencias ni tocar el núcleo `#![no_std]`.

### Opción B: reimplementar benchmarks equivalentes desde cero bajo licencia MIT

- Evitaría la presencia de un archivo GPL-2.0-or-later en `benchmarks/`.
- Sin embargo, rompería la comparabilidad directa con los números clásicos de
  Octane usados en evaluaciones externas y añadiría mantenimiento innecesario.

### Opción C: mantener solo las 8 cargas actuales

- Cero cambios y cero riesgo de licencias, pero deja fuera del laboratorio los
  dos programas orientados a objetos más citados frente a `quickjs-ng` y
  `hermes`.

## Decisión

Se adopta la **Opción A**:

1. Se añaden `benchmarks/workloads/richards.js` (`545` líneas, **BSD-3-Clause**)
   y `benchmarks/workloads/deltablue.js` (`893` líneas, **GPL-2.0-or-later**)
   procedentes de `chromium/octane` (`570ad1ccfe86e3eecba0636c8f932ac08edec517`),
   conservando sus algoritmos y encabezados de licencia originales.
2. El arnés standalone ejecuta 100 iteraciones por carga e imprime un resultado
   verificable (`richards:100:2322:928` y `deltablue:100:ok`). En `deltablue.js`,
   `alert(msg)` se define como `throw new Error(msg)` para que cualquier fallo
   interno aborte con error explícito en lugar de depender de un global de
   navegador.
3. Se amplía `WORKLOADS` en `benchmarks/lab/src/main.rs` de `8` a `10` entradas
   (`80` series en total) y se actualiza la nota descriptiva en
   `benchmarks/lab/src/report.rs` y `benchmarks/README.md` documentando la
   separación de licencias.
4. No se modifica el núcleo del motor ni `backends/negu-aot/`; tampoco se
   incorpora código GPL a los crates de `crates/` ni a `libnegu`.

## Evidencia

Corrida completa `./target/release/negu-lab measure` con las 10 cargas y los 4
motores fijados (`benchmarks/results/20261226T145700Z_deiver-HP-Laptop-15-fc0xxx/`,
ignorado por git):

- **Fecha UTC:** `2026-12-26T14:57:00Z`
- **Commit base:** `893d9394905f` (`dirty=true` por los archivos de este ADR aún
  sin commitear)
- **Entorno:** AMD Ryzen 7 7730U with Radeon Graphics (16 núcleos), GNU/Linux,
  kernel `7.0.0-56-generic`, `x86_64`
- **Toolchain:** `rustc 1.97.1 (8bab26f4f 2026-07-14)`, `gcc 15.2.0`,
  `cmake 3.31.8`, `ninja 1.11.1`
- **Validación cruzada:** **80/80 series**, **10/10 cargas consistentes** y
  **0 fallos** (`richards:100:2322:928` y `deltablue:100:ok` idénticos en los 4
  motores tanto desde fuente como desde bytecode precompilado).

### Resultados de `richards` (`16 139 B` fuente, `n = 10`, `1 warmup`)

| Motor (modo) | Mediana | stdev | p95 | p99 | Pico RSS (mediana) | Compilación | Artefacto |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `hermes` (fuente) | `173.70 ms` | `26.73 ms` | `230.11 ms` | `251.99 ms` | `12.62 MiB` | — | — |
| `mquickjs` (fuente) | `240.00 ms` | `2.50 ms` | `244.64 ms` | `246.03 ms` | `2.96 MiB` | — | — |
| `quickjs-ng` (fuente) | `418.25 ms` | `28.47 ms` | `479.26 ms` | `500.84 ms` | `3.48 MiB` | — | — |
| `negu` (T1, fuente) | `1.277 s` | `19.33 ms` | `1.294 s` | `1.296 s` | `4.94 MiB` | — | — |
| `hermes@hbc` | `168.32 ms` | `1.79 ms` | `171.39 ms` | `171.59 ms` | `10.14 MiB` | `4.97 ms` | `8 990 B` (`0.56×`) |
| `mquickjs@bc` | `244.01 ms` | `2.38 ms` | `248.55 ms` | `250.12 ms` | `2.72 MiB` | `1.91 ms` | `13 680 B` (`0.85×`) |
| `quickjs-ng@bc` | `426.14 ms` | `14.64 ms` | `453.77 ms` | `464.40 ms` | `3.51 MiB` | `2.01 ms` | `5 750 B` (`0.36×`) |
| `negu@nbc` (T1) | `1.277 s` | `53.77 ms` | `1.390 s` | `1.423 s` | `4.15 MiB` | `1.98 ms` | `10 631 B` (`0.66×`) |

### Resultados de `deltablue` (`26 178 B` fuente, `n = 10`, `1 warmup`)

| Motor (modo) | Mediana | stdev | p95 | p99 | Pico RSS (mediana) | Compilación | Artefacto |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `hermes` (fuente) | `346.16 ms` | `7.37 ms` | `361.10 ms` | `366.16 ms` | `17.17 MiB` | — | — |
| `mquickjs` (fuente) | `455.12 ms` | `8.35 ms` | `471.70 ms` | `472.55 ms` | `51.14 MiB` | — | — |
| `quickjs-ng` (fuente) | `796.36 ms` | `5.34 ms` | `807.41 ms` | `807.68 ms` | `3.74 MiB` | — | — |
| `negu` (T1, fuente) | `1.852 s` | `19.72 ms` | `1.876 s` | `1.876 s` | `5.90 MiB` | — | — |
| `hermes@hbc` | `337.82 ms` | `3.31 ms` | `343.75 ms` | `344.63 ms` | `14.19 MiB` | `8.31 ms` | `16 582 B` (`0.63×`) |
| `mquickjs@bc` | `460.70 ms` | `3.33 ms` | `462.03 ms` | `462.18 ms` | `51.04 MiB` | `2.65 ms` | `25 624 B` (`0.98×`) |
| `quickjs-ng@bc` | `795.49 ms` | `12.32 ms` | `817.11 ms` | `819.66 ms` | `3.71 MiB` | `2.31 ms` | `10 671 B` (`0.41×`) |
| `negu@nbc` (T1) | `1.839 s` | `8.71 ms` | `1.853 s` | `1.856 s` | `5.13 MiB` | `2.71 ms` | `18 497 B` (`0.71×`) |

Lectura honesta de la línea base:

- **Velocidad de ejecución:** Negu T1 queda `3.05×` más lento que `quickjs-ng`
  y `7.35×` más lento que `hermes` en `richards` fuente (`3.00×` y `7.59×` en
  bytecode), y `2.33×` / `5.35×` en `deltablue` fuente (`2.31×` / `5.44×` en
  bytecode).
- **Pico RSS:** Negu mantiene `4.94`/`4.15 MiB` en `richards` y
  `5.90`/`5.13 MiB` en `deltablue`, por debajo de `hermes` (`12.62`/`10.14` y
  `17.17`/`14.19 MiB`) y muy por debajo de `mquickjs` en `deltablue` (`8.67×`
  menor en fuente y `9.95×` menor en bytecode), aunque por encima de
  `quickjs-ng` (`3.48`/`3.51` y `3.74`/`3.71 MiB`).
- **Compilación:** Negu (`1.98 ms` / `2.71 ms`) iguala el orden de magnitud de
  `quickjs-ng` (`2.01 ms` / `2.31 ms`) y `mquickjs` (`1.91 ms` / `2.65 ms`),
  superando a `hermes` (`4.97 ms` / `8.31 ms`).

### Verificación de `negu-lab` y paridad T0/T1

- `negu run --tier t0` y `--tier t1` devuelven salida idéntica en ambas cargas.
- `cargo test -p negu-lab`: `12/12 ok`.

## Consecuencias

- El laboratorio pasa a medir **80 series** (10 cargas × 4 motores × 2 modos)
  con cobertura directa de código orientado a objetos clásico.
- Las futuras optimizaciones del intérprete T1 y de la VM disponen de un oráculo
  reproducible de velocidad y RSS para `richards` y `deltablue`.
- `benchmarks/workloads/deltablue.js` introduce un archivo **GPL-2.0-or-later**
  dentro del repositorio de benchmarks; debe mantenerse estrictamente separado
  de los crates del motor, de la ABI C y de cualquier distribución binaria de
  `libnegu`.
- Sin impacto en perfiles (`Nano`/`Core`/`Full`/`Performance`), portabilidad
  `no_std`, `wasm32`, tamaño binario del motor ni ABI C.
