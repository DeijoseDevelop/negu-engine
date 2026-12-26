# ADR-0051: Ampliación del corpus diferencial, ratchet completo Test262 y re-medición

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5–6 (consolidación previa a Fase 7)
- **Especificación v4.0:** §18, §20, §21, §23

## Contexto

Tras resolver los hallazgos de la segunda auditoría externa en
`ADR-0048` (`9b29746`), `ADR-0049` (`3847113`) y `ADR-0050` (`aef8dfe`),
quedaba pendiente:

1. Ampliar [`tests/differential/corpus.js`](../../tests/differential/corpus.js)
   con todos los casos corregidos (y confirmar paridad en AOT `corpus-native`).
2. Sustituir la passlist reducida (`432` pruebas en `ADR-0047`) por un
   ratchet completo que bloquee regresiones en **todas** las pruebas aprobadas
   de los 31 directorios ampliados de `tc39/test262`.
3. Re-medir Test262, rendimiento de 8 000 declaraciones `var` globales,
   `negu-lab` frente a `quickjs-ng v0.19.0`, aislamiento de Nano e invariantes
   del repositorio.

Durante la ejecución de `corpus-native` y Test262 ampliado aparecieron dos
correcciones adicionales cubiertas en este ADR:

- `backends/negu-aot/crates/negu-aot-rt/src/abi.rs` (`negu_aot_rt_frame_enter`):
  el límite de profundidad AOT devolvía `AOT_MOTOR_ERR(StackOverflow)` en lugar
  de un `RangeError` atrapable (`AOT_THROWN`), divergiendo de la VM y de
  QuickJS-ng en `try { recBoom(); } catch (e)`.
- `crates/negu-vm/src/lib.rs` (`op::DEL_PROP` / `op::DEL_ELEM`): se leía
  `self.frames[s.top].fn_idx` después de invocar `self.proxy_delete(...)`, que
  podía desenrollar la pila en `built-ins/Proxy` y provocar pánico por índice
  fuera de rango.

## Opciones consideradas

### Opción A: mantener la passlist de 432 pruebas

- Rápida, pero deja más de 15 000 pruebas aprobadas sin protección contra
  regresiones silenciosas.

### Opción B: ratchet completo sobre las 31 carpetas + corpus diferencial 3 vías

- Bloquea el 100 % de las pruebas aprobadas de Test262 ampliado en
  `conformance/regression_passlist.txt` (solo si su verificación tarda ≤90 s).
- Valida `diff -u` de `0 B` entre `quickjs-ng v0.19.0`, `negu run` y
  `negu build --target native` (54 casos).
- Registra con total transparencia las mejoras, el coste en bucles calientes
  y las brechas abiertas antes de Fase 7.

## Decisión

Se adopta la **Opción B**. El caso `var a = [1]; a.push(a); a.join()` se
mantiene en `embedder_safety.rs` (no en `corpus.js`) porque ECMA-262 §23.1.3.15
devuelve `""` en el ciclo (`"1,"`), mientras `quickjs-ng v0.19.0` lanza
`RangeError`.

## Evidencia

Entorno: `AMD Ryzen 7 7730U` (16 núcleos), Linux `x86_64` (`7.0.0-56-generic`),
`rustc 1.97.1 (8bab26f4f 2026-07-14)`, `gcc 15.2.0`.

### 1. Conformidad `tc39/test262` (`3bdf15a6e251`)

Porcentaje calculado sobre `passed / (passed + failed)` (mismo denominador que
`ADR-0047`):

| Suite | `ADR-0047` | `ADR-0051` | Delta | Failed | Skipped | Crashed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 17 dirs base | 12 770 (`42.3%`) | **13 755** (`45.5%`) | **+985** | 16 456 | 1 051 | **0** |
| 31 dirs ampliados | 14 578 (`39.2%`) | **15 615** (`42.0%`) | **+1 037** | 21 533 | 1 052 | **0** |

Destacan `built-ins/Date` (`361 → 367`), `built-ins/Proxy` (`97 → 99`,
`0 crashed` tras corregir `DEL_PROP`/`DEL_ELEM`), `built-ins/Error`
(`27 → 30`), `built-ins/Promise` (`188 → 193`), `built-ins/RegExp`
(`400 → 405`) y `built-ins/TypedArray` (`61 → 64`).

### 2. Corpus diferencial 3 vías y passlist completa

- `tests/differential/corpus.js`: **`54` casos** (`44 → 54`), `diff -u` de
  **`0 B`** entre `benchmarks/vendor/quickjs-ng/build/qjs`,
  `./target/release/negu run` y `./target/release/negu build --target native`.
- `conformance/regression_passlist.txt`: **`15 615 / 15 615`** aprobadas,
  `0` regresiones, tiempo total medido: **`10.86 s`**.

### 3. Regresión de 8 000 declaraciones `var` globales

Script sintético `var g0=0; ... var g7999=7999; g7999;` medido con
`/usr/bin/time`:

- `negu run` (`release`): **`0.03 s`**, pico RSS `13 652 KiB` (antes `>30 s`
  por clonado/escaneo en `shape.rs`).
- `quickjs-ng v0.19.0`: **`0.11 s`**, pico RSS `4 264 KiB`.

### 4. Laboratorio comparativo `negu-lab` (`20261226T142608Z`)

Datos crudos en
`benchmarks/results/20261226T142608Z_deiver-HP-Laptop-15-fc0xxx/`.
`negu` en modo `Core --tier t1` (`dirty=true` durante la medición tras la
corrección de `DEL_PROP`), comparado contra `quickjs-ng v0.19.0` (`-O3`):

| Carga | `negu` fuente | `negu@nbc` | `qjs` fuente | `qjs@bc` | RSS `negu` / `qjs` (`@bc`) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `startup` | 1.76 ms | 1.61 ms | 1.51 ms | 1.26 ms | 3.79 / 3.44 MiB |
| `fibonacci` | 124.87 ms | 125.77 ms | 30.61 ms | 30.40 ms | 3.78 / 3.39 MiB |
| `arithmetic-loop` | 3.162 s | 3.200 s | 233.03 ms | 227.50 ms | 3.62 / 3.44 MiB |
| `closures` | 215.84 ms | 217.03 ms | 29.01 ms | 28.77 ms | 4.37 / 3.62 MiB |
| `object-shapes` | 222.42 ms | 224.78 ms | 99.14 ms | 94.72 ms | **21.12** / 32.62 MiB |
| `array-ops` | 781.08 ms | 774.47 ms | 313.18 ms | 308.01 ms | **17.10** / 26.28 MiB |
| `string-build` | 34.80 ms | 33.98 ms | 7.67 ms | 6.89 ms | 7.49 / 3.75 MiB |
| `app-bundle` | 9.87 ms | 3.53 ms | 7.49 ms | 2.08 ms | 4.63 / 3.79 MiB |

Validación cruzada 8/8 idéntica en todas las series. Nota honesta: las
comprobaciones de `ToPrimitive` y modo estricto añadieron un ligero coste en
T1 (`arithmetic-loop` pasó de `2.904 s` en `ADR-0047` a `3.162 s`). `negu`
mantiene ventaja de pico RSS en `object-shapes` (`−35.3%`) y `array-ops`
(`−34.9%`), pero sigue por detrás en velocidad pura frente a `quickjs-ng`
en las cargas de CPU (`~2.2×–14.1×`).

### 5. Auditoría de invariantes

- `Cargo.lock` raíz: `11` paquetes internos, **`0` dependencias externas**.
- `unsafe`: aislado exclusivamente en `crates/negu-ffi/src/abi.rs` y
  `backends/negu-aot/crates/negu-aot-rt/src/abi.rs`.
- `ObjectKind`: ≤ `16 B` (validado en `gc_stress` y `semantics_regression`).
- `check-nano-symbols.sh target/release/examples/nano`: limpio (cero símbolos
  de T1 o capa 2 filtrados).
- Historial git reciente: cero marcas de agua.

## Consecuencias

- Las `15 615` pruebas aprobadas de Test262 quedan bloqueadas contra
  regresiones en `10.86 s`.
- La paridad diferencial de 3 vías (`qjs`, `negu run`, `negu build --target native`)
  cubre ahora `54` casos incluyendo seguridad de pila, `ToPrimitive`,
  iterables, JSON getters/reviver, campos de clase y modo estricto.
- Brechas principales aún abiertas antes de Fase 7: `TypedArray` (`64/1453`),
  `RegExp` (`405/1897`), `Promise` (`193/736`), `Error` (`30/93`), zonas
  horarias locales en `Date` (UTC-0), `Intl` con CLDR completo y brecha de
  velocidad de T1 frente a `quickjs-ng` / Hermes V1.
