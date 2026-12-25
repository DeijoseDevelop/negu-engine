# ADR-0027: Compresión de `ObjectKind`, bucle caliente T1, `.nbc` zero-copy y nota de `negu-lab`

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5 (cierre de deudas técnicas de rendimiento y memoria)
- **Especificación v4.0:** secciones 7, 10, 11, 13, 19 y 21

## Contexto

La comparativa de Fase 5 publicada en `ADR-0025` mostró dos regresiones
medibles frente a la línea base de Fase 3 (`ADR-0015`):

1. `object-shapes` subió de `192.48 ms / 25.64 MiB` a `260.37 ms / 40.54 MiB`
   al crecer el tamaño de `ObjectKind` por añadir variantes inline de capa 2
   (`BoundFunction`, `Accessor`, `TypedArray`, `DataView`, `RegExp`, `Promise`,
   `Generator`, colecciones y `ArrayBuffer`).
2. `arithmetic-loop` subió de `2.696 s` a `3.253 s` (`negu-lab`) /
   `3814.278 ms` (`negu benchmark --mode bytecode`) y `closures` subió de
   `198.66 ms` a `240.33 ms`, porque `op::REM`, `op::DIV`, operaciones bit a
   bit, `op::NEG` y los accesos `LOAD_CELL`/`STORE_CELL`/`LOAD_UPVAL`/
   `STORE_UPVAL` quedaron relegados a `dispatch_cold`, mientras que
   `LOAD_GLOBAL`, `GET_PROP`, `ADD`, `SUB`, `MUL` y `SET_ELEM` forzaban
   `reload_frame = true` incluso sin cambiar de marco ni de `pc`.

Además:

- `VerifiedModule` clonaba el bloque `CODE` fuera de la imagen `.nbc` en lugar
  de compartir la vista inmutable sobre la carga original.
- El pie de tabla en `benchmarks/lab/src/report.rs` seguía mencionando
  `"modo T0"` tras haber pasado T1 a ser el nivel por defecto (`ADR-0020`).

## Opciones consideradas

### Opción A: `Box<...>` en variantes pesadas de `ObjectKind` + restauración de opcodes calientes + `Arc<[u8]>` zero-copy

- Extrae `BoundFunctionData`, `AccessorData`, `TypedArrayData`, `DataViewData`,
  `RegExpData` y `PromiseData`, y envuelve en `Box` todas las variantes pesadas
  de `ObjectKind`, manteniendo en línea `Ordinary`, `Error`, `Upvalue`,
  `PrimitiveWrapper` y `Proxy`. Impone en tiempo de compilación
  `assert!(size_of::<ObjectKind>() <= 24)`.
- Corrige `OBJECT_HEADER_BYTES = core::mem::size_of::<HeapObject>()` para que
  la contabilidad del heap refleje el tamaño real de cabecera.
- Restaura `DIV`, `REM`, `BIT_AND`, `BIT_OR`, `BIT_XOR`, `SHL`, `SHR`, `USHR`,
  `NEG`, `LOAD_CELL`, `STORE_CELL`, `LOAD_UPVAL` y `STORE_UPVAL` en
  `Runner::run_until_depth` con rutas rápidas `Int32` y helper
  `#[inline(never)] slow_bitop` para no inflar el marco de pila en modo debug.
- Comprueba `PropIcTable` directamente en `LOAD_GLOBAL` y `GET_PROP` cuando T1
  está activo, y recarga el marco (`reload_frame = true`) únicamente si
  `self.frames.len() - 1 != top || self.frames[top].pc != pc`.
- Almacena `image: Arc<[u8]>` y `code_range: (usize, usize)` en
  `VerifiedModule` (`code(&self)` devuelve una rebanada directa sin copia),
  añadiendo `decode_and_verify_arc` y `Engine::load_nbc_arc`.

### Opción B: `mmap` POSIX directo en `negu-bytecode`

- Permitiría mapear archivos `.nbc` grandes directamente desde disco.
- Descartada en el núcleo porque `negu-bytecode` es `#![no_std] + alloc`, exige
  cero `unsafe` (`unsafe_code = "deny"`) y cero dependencias externas
  (`AGENTS.md` §3.2, §3.6 y §3.7). Un mapeo desde host puede seguir
  construyéndose externamente sobre `decode_and_verify_arc` sin contaminar el
  núcleo.

### Opción C: mantener `ObjectKind` plano y posponer la limpieza de `run_until_depth`

- Descartada porque penaliza cada objeto ordinario en el heap y degrada el
  rendimiento de bucles numéricos y acceso monomórfico a propiedades.

## Decisión

Se adopta la **Opción A** y se actualiza la nota de `benchmarks/lab/src/report.rs`
para reflejar que Negu ejecuta en nivel adaptativo T1 por defecto (`ADR-0020`).
El uso de `mmap` POSIX directo queda explícitamente descartado dentro del
núcleo.

También se corrige un bug detectado por la propia suite durante el cambio:
`bigint_binop` devuelve `Ok(Some(Value::UNDEFINED))` tras lanzar una excepción
JS (`throw_new_error`), por lo que `slow_bitop` debe retornar `Result<(), VmError>`
y dejar que el bucle principal compruebe `self.frames.len() - 1 != top ||
self.frames[top].pc != pc` para activar `reload_frame` cuando corresponda.

## Evidencia

- **Commit base:** `82f1fc9`
- **Entorno:** `rustc 1.97.1` (`x86_64-unknown-linux-gnu`), Linux x86_64, perfil
  `--release`.
- **Metodología:** `negu benchmark benchmarks/workloads/<carga>.js --mode bytecode --runs 5 --warmup 1`
  frente a la línea base de `ADR-0025` (`--mode bytecode --runs 9 --warmup 2`).
- **Tamaños estructurales (`gc_stress::object_kind_stays_compact_and_reports_heap_object_size`):**
  - `size_of::<ObjectKind>() = 16 B` (límite estático `<= 24 B`).
  - `size_of::<HeapObject>() = 80 B`.

| Carga (`--mode bytecode`) | `ADR-0025` mediana | `ADR-0027` mediana | Cambio | `stdev` | `p95/p99` | `min` / `max` | `peak_heap` (`gc`) |
|---------------------------|-------------------:|-------------------:|-------:|--------:|----------:|--------------:|-------------------:|
| `arithmetic-loop` | `3814.278 ms` | `2751.663 ms` | **−27.9%** | `145.409 ms` | `3068.339 ms` | `2728.862 / 3068.339 ms` | `39936 B` (`gc=0`) |
| `closures` | `224.509 ms` | `224.563 ms` | `0.0%` | `20.075 ms` | `240.119 ms` | `190.512 / 240.119 ms` | `272288 B` (`gc=0`) |
| `object-shapes` | `235.569 ms` | `178.006 ms` | **−24.4%** | `4.450 ms` | `186.937 ms` | `175.178 / 186.937 ms` | `17640234 B` (`gc=5`) |
| `array-ops` | `767.095 ms` | `682.214 ms` | **−11.1%** | `12.894 ms` | `701.368 ms` | `669.677 / 701.368 ms` | `4040635 B` (`gc=1`) |

Nota: la tabla comparativa completa de 4 motores en `negu-lab` y T0 vs. T1 con
`--runs 9 --warmup 2` se publicará en `ADR-0031` al cerrar el bloque de deudas.
En `closures` la mediana se mantuvo estable (`224.5 ms`) con dispersión alta
(`min=190.512 ms`, `stdev=20.075 ms`). En `object-shapes`, `array_set` y
`OBJECT_HEADER_BYTES` pasan a contabilizar el tamaño real de `HeapObject`
(`80 B`), por lo que el test `gc_stress::array_set_checks_oom_before_mutating`
calcula su límite a partir de `size_of::<HeapObject>() + size_of::<ArrayStorage>()`.

## Consecuencias

- Cada objeto ordinario ocupa significativamente menos memoria en el heap y
  `object-shapes` recupera rendimiento por debajo de la línea base de Fase 3.
- Las rutas calientes de aritmética entera, resto, operadores bit a bit y
  acceso monomórfico a propiedades evitan `dispatch_cold` y recargas
  redundantes del marco.
- El bloque `CODE` de `.nbc` puede compartirse entre contextos sin copia extra
  vía `Arc<[u8]>` y sin introducir `unsafe`.
- Los objetos de variantes menos frecuentes (arrays, funciones, colecciones,
  promesas, generadores) añaden una indirección `Box`, que queda acotada por
  la mejora de localidad de caché en el vector de objetos.
- `phase4_host` continúa pasando en la pila de 2 MiB del perfil debug.
