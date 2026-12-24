# ADR-0015: Cierre de Fase 3 — deudas semánticas, caché de shapes, línea base Test262 y comparativa de 4 motores

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 3 (cierre)
- **Especificación v4.0:** secciones 08, 15, 21, 22, 23 y 24

## Contexto

Tras habilitar el frontend ECMAScript, el formato `.nbc` verificable, la VM
T0 y el corredor `negu-test262` (`ADR-0011`–`ADR-0014`), quedaban cinco deudas
concretas para cerrar formalmente la puerta de salida de la Fase 3:

1. Reasignación a variables `const` sin lanzar `TypeError`.
2. Ejecución de bloques `finally` ante salidas abruptas (`return`, `break`,
   `continue`).
3. Pico RSS anómalo en `object-shapes` (`202.57 MiB` para 200k objetos).
4. Lentitud de `phase3_conformance.rs` en modo debug por correr
   `arithmetic-loop.js` (10M iteraciones × 2) dentro de `cargo test --workspace`.
5. Publicación de la primera corrida real de `tc39/test262` y de la comparativa
   completa de los 4 motores en `negu-lab` (fuente y precompilado).

## Opciones consideradas

### Opción A: resolver todas las deudas de raíz y publicar cifras crudas (adoptada)

- En `negu-runtime/src/shape.rs`, cachear formas raíz por prototipo
  (`proto_roots: BTreeMap<Option<u32>, ShapeId>`) en `ShapeTable::create_with_proto`
  (antes se creaba una forma raíz nueva en cada `alloc_ordinary(Some(proto))`,
  generando ~800k shapes en `object-shapes`).
- En `negu-compiler/src/codegen.rs`, propagar `is_const` a través de *upvalues*
  y emitir `throw new TypeError("Assignment to constant variable.")` al
  reasignar un enlace `const`; además, rastrear `active_finally` para emitir
  los bloques `finally` envolventes antes de `return`, `break` y `continue`.
- Marcar el test pesado de 6 cargas largas como
  `#[cfg_attr(debug_assertions, ignore)]` en `phase3_conformance.rs` para
  mantener `cargo test --workspace` rápido en CI, ejecutando igualmente las 6
  cargas en `--release`.
- Fijar el commit exacto de `tc39/test262`
  (`3bdf15a6e251c469fea90cc613486b84272785a7`, 2026-12-20) en
  `conformance/test262.toml` y ejecutar las 17 categorías sin *cherry-picking*.
- Ejecutar `negu-lab measure` sobre los 4 motores (`hermes`, `mquickjs`,
  `negu`, `quickjs-ng`) en ambas dimensiones (fuente y precompilado).

### Opción B: posponer `ShapeTable`, Test262 y la comparativa de 4 motores a Fase 4

- Descartada: vulnera la regla de puerta de salida de `AGENTS.md` §5 y oculta
  una regresión de memoria de 8× antes de diseñar la ABI C (`libnegu`).

## Decisión

Se adopta la **Opción A** y se cierra formalmente la **Fase 3**. No se afirma
conformidad ECMAScript completa ni superioridad de throughput: las brechas de
T0 frente a motores maduros y el trabajo pendiente de Test262 se registran
explícitamente como entrada para Fase 4 y Fase 5.

## Evidencia

### 1. Corrección de caché de shapes (`object-shapes`, antes vs. después)

| Métrica | Antes (`461423c`) | Después (`ShapeTable::proto_roots`) | Cambio |
|---|---:|---:|---:|
| `negu/object-shapes` RSS | 202.57 MiB | **25.64 MiB** | **−87.3%** |
| `negu/object-shapes@nbc` RSS | 202.22 MiB | **25.54 MiB** | **−87.4%** |
| `negu/object-shapes` mediana | 405.23 ms | **192.48 ms** | **2.11× más rápido** |
| `negu/object-shapes@nbc` mediana | 399.05 ms | **192.68 ms** | **2.07× más rápido** |

### 2. Comparativa reproducible de 4 motores (`negu-lab`, 64/64 series)

Corrida `benchmarks/results/20261224T223405Z_deiver-HP-Laptop-15-fc0xxx`
(`rustc 1.97.1`, AMD Ryzen 7 7730U, Linux x86-64, kernel `7.0.0-56-generic`,
validación cruzada consistente en las 8/8 cargas y 64/64 series con 0 fallos):

| Carga (fuente) | Negu T0 | QuickJS-ng v0.19.0 | MicroQuickJS | Static Hermes |
|---|---:|---:|---:|---:|
| `startup` (n=30) | **1.10 ms** (2.81 MiB) | 1.27 ms (3.38 MiB) | 742.3 µs (1.97 MiB) | 5.10 ms (11.48 MiB) |
| `app-bundle` | **6.39 ms** (5.69 MiB) | 7.34 ms (4.11 MiB) | 21.02 ms (2.83 MiB) | 34.85 ms (16.77 MiB) |
| `object-shapes` | 192.48 ms (**25.64 MiB**) | 98.14 ms (32.52 MiB) | 51.71 ms (32.51 MiB) | 53.98 ms (33.57 MiB) |
| `array-ops` | 780.67 ms (**16.12 MiB**) | 322.15 ms (26.19 MiB) | 425.84 ms (25.47 MiB) | 666.72 ms (20.29 MiB) |
| `closures` | 198.66 ms (3.05 MiB) | 29.60 ms (3.62 MiB) | 26.77 ms (2.09 MiB) | 31.51 ms (11.65 MiB) |
| `fibonacci` | 166.87 ms (2.79 MiB) | 31.46 ms (3.33 MiB) | 25.34 ms (1.96 MiB) | 28.42 ms (11.47 MiB) |
| `string-build` | 1.127 s (4.59 MiB) | 8.00 ms (3.61 MiB) | 1.306 s (65.84 MiB) | 8.81 ms (14.17 MiB) |
| `arithmetic-loop` | 2.696 s (2.81 MiB) | 234.76 ms (3.37 MiB) | 251.99 ms (1.96 MiB) | 399.81 ms (11.59 MiB) |

| Precompilado (`@nbc`/`@bc`/`@hbc`) | Negu T0 (`@nbc`) | QuickJS-ng (`@bc`) | MicroQuickJS (`@bc`) | Static Hermes (`@hbc`) |
|---|---:|---:|---:|---:|
| `startup` (n=30) | 1.10 ms (2.66 MiB, 326 B) | 1.08 ms (3.22 MiB, 85 B) | 716.7 µs (1.96 MiB, 296 B) | 4.87 ms (9.20 MiB, 342 B) |
| `app-bundle` | 2.16 ms (3.26 MiB, 91475 B) | 1.79 ms (3.62 MiB, 53671 B) | 1.26 ms (2.08 MiB, 160640 B) | 3.36 ms (9.21 MiB, 43663 B) |
| Compilación `app-bundle` | **5.99 ms** | 7.61 ms | 20.83 ms | 30.23 ms |
| `string-build` | 736.66 ms (4.59 MiB) | 8.03 ms (3.66 MiB) | 1.458 s (65.76 MiB) | 9.74 ms (11.82 MiB) |

Tamaño de binario CLI (`text+data+bss`): Negu **1046 KiB** (1269 KiB archivo,
0 deps externas, 0 `unsafe`) frente a MicroQuickJS 359 KiB, QuickJS-ng
1356 KiB y Static Hermes 6588 KiB.

### 3. Línea base `tc39/test262` (`3bdf15a6e251`, 2026-12-20)

Archivo crudo local: `conformance/results/fase3_baseline.json` (ignorado en
git). Tanto `harness/sta.js` como `harness/assert.js` compilan y ejecutan con
código de salida `0`.

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 230 | 2688 | 176 | 0 |
| `built-ins/Boolean` | 0 | 49 | 2 | 0 |
| `built-ins/Error` | 5 | 78 | 10 | 0 |
| `built-ins/Function` | 22 | 437 | 50 | 0 |
| `built-ins/JSON` | 24 | 112 | 30 | 0 |
| `built-ins/Math` | 55 | 271 | 1 | 0 |
| `built-ins/Number` | 71 | 255 | 14 | 0 |
| `built-ins/Object` | 63 | 3222 | 130 | 0 |
| `built-ins/String` | 128 | 1058 | 52 | 0 |
| `language/block-scope` | 39 | 55 | 51 | 0 |
| `language/comments` | 39 | 12 | 1 | 0 |
| `language/expressions` | 1580 | 3155 | 6506 | 0 |
| `language/function-code` | 42 | 175 | 0 | 0 |
| `language/identifiers` | 134 | 74 | 60 | 0 |
| `language/literals` | 298 | 123 | 115 | 0 |
| `language/statements` | 1070 | 2643 | 5744 | 0 |
| `language/types` | 74 | 35 | 4 | 0 |
| **Total** | **3874** | **14442** | **12946** | **0** |

**Cobertura actual:** `3874 / 18316` pruebas ejecutadas (`21.2%`), **0 crashes**
en **31,262** archivos procesados.

## Consecuencias

- La **Fase 3** queda formalmente cerrada con línea base reproducible tanto
  en rendimiento/memoria (4 motores, fuente y precompilado) como en
  conformidad real (`tc39/test262`, 0 crashes).
- Los datos revelan con claridad las prioridades de Fase 5: elevar la tasa de
  aprobados de Test262 (empezando por `Boolean` constructor, `Object`/`Array`/
  `String`/`Function` edge cases y `ToPrimitive`/`valueOf`/`toString`) y
  atacar el rendimiento de bucles/llamadas/cadenas mediante **T1 adaptativo**
  (inline caches, superinstrucciones y concatenación optimizada).
- Queda despejado el inicio de la **Fase 4**: ABI C estable (`negu.h` /
  `libnegu`), cola de microtasks/jobs, CLI completo (`negu benchmark`) y
  soporte P0 Linux/Windows/macOS.
