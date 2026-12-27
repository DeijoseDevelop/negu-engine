# ADR-0058: ampliar la conformidad por perfil mediante iteradores y operaciones observables

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5
- **Especificación v4.0:** §§21–23

## Contexto

La indexación directa de patrones omitía métodos de usuario y el cierre del
iterador. Sumar un literal Number en las actualizaciones de BigInt mezclaba
tipos. La lista de ADR-0056 fija 19 434 casos que deben seguir pasando.

## Opciones consideradas

1. Descomponer las actualizaciones en operaciones aritméticas existentes.
   Ahorra opcodes pero obliga a duplicar la conversión observable y la
   selección del tipo de unidad en el compilador.
2. Compartir la semántica de iteración y conversión en la VM y añadir
   instrucciones verificables. Requiere sincronizar ambos backends nativos.

## Decisión

Adoptamos la segunda opción. En NBC 1.2, `INC` y `DEC` (0x70 y 0x71)
guardan el valor numérico anterior en un registro para el postfijo y dejan
el nuevo en el acumulador. `FOR_OF_CLOSE` (0x7a) recibe el registro del
iterador. Los lectores nuevos conservan el bytecode anterior. Los lectores
antiguos rechazan las instrucciones desconocidas. AOT puede delegar funciones
no soportadas al intérprete.

El frontend reconoce escapes de identificadores y métodos generadores y
asíncronos de objeto, comprueba errores tempranos e infiere nombres en
inicializadores. Core y Full utilizan el protocolo de iteración en patrones
y combinadores de promesas. Se amplían los métodos simbólicos de RegExp,
las siete operaciones de conjuntos, Array y TypedArray. Nano conserva su
selección de biblioteca.

## Evidencia

Test262 `3bdf15a6e251`, mediante `negu-test262 run` con `--profile nano`,
Core por defecto y `--expanded` con Core y con `negu-engine/full` en un
directorio de compilación separado. Se contrastan las dos listas de
`--write-passlist` con `cmp` y se ejecuta `--check-passlist`.

En el barrido se detectó que `concat` podía recorrer miles de millones de
índices e internar sus nombres. Ahora se valida el límite de 53 bits antes
de leer índices y se descuenta presupuesto incluso por los huecos. La prueba
con 10 000 índices y presupuesto de 500 falló antes de la corrección.

Se conservan los 19 434 casos base y se verifican 23 048 de 23 048 de la nueva lista.
Nano y Core tienen denominadores distintos. Las tasas excluyen omisiones.

| Serie | Aprobadas | Fallidas | Omitidas | Crashes |
|---|---:|---:|---:|---:|
| Nano, 17 directorios | 11 884 (`73.3%`) | 4 336 | 15 042 | **0** |
| Core, 17 directorios | 20 177 (`66.8%`) | 10 034 | 1 051 | **0** |
| Core y Full, 31 directorios | 23 048 (`62.0%`) | 14 100 | 1 052 | **0** |

Core ampliado por directorio, con la misma lista de aprobadas en Full.

| Directorio | Passed | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|
| `built-ins/Array` | 2349 | 745 | 0 | 0 |
| `built-ins/ArrayBuffer` | 48 | 174 | 0 | 0 |
| `built-ins/BigInt` | 28 | 49 | 0 | 0 |
| `built-ins/Boolean` | 44 | 7 | 0 | 0 |
| `built-ins/DataView` | 200 | 360 | 0 | 0 |
| `built-ins/Date` | 368 | 246 | 0 | 0 |
| `built-ins/Error` | 48 | 45 | 0 | 0 |
| `built-ins/Function` | 313 | 196 | 0 | 0 |
| `built-ins/JSON` | 75 | 91 | 0 | 0 |
| `built-ins/Map` | 102 | 105 | 0 | 0 |
| `built-ins/Math` | 211 | 116 | 0 | 0 |
| `built-ins/Number` | 237 | 103 | 0 | 0 |
| `built-ins/Object` | 2810 | 605 | 0 | 0 |
| `built-ins/Promise` | 436 | 300 | 0 | 0 |
| `built-ins/Proxy` | 108 | 202 | 1 | 0 |
| `built-ins/Reflect` | 76 | 77 | 0 | 0 |
| `built-ins/RegExp` | 561 | 1336 | 0 | 0 |
| `built-ins/Set` | 296 | 88 | 0 | 0 |
| `built-ins/String` | 836 | 402 | 0 | 0 |
| `built-ins/Symbol` | 27 | 71 | 0 | 0 |
| `built-ins/TypedArray` | 540 | 913 | 0 | 0 |
| `built-ins/WeakMap` | 50 | 91 | 0 | 0 |
| `built-ins/WeakSet` | 31 | 54 | 0 | 0 |
| `language/block-scope` | 46 | 99 | 0 | 0 |
| `language/comments` | 41 | 11 | 0 | 0 |
| `language/expressions` | 6627 | 3589 | 1025 | 0 |
| `language/function-code` | 207 | 10 | 0 | 0 |
| `language/identifiers` | 199 | 69 | 0 | 0 |
| `language/literals` | 253 | 283 | 0 | 0 |
| `language/statements` | 5781 | 3650 | 26 | 0 |
| `language/types` | 100 | 13 | 0 | 0 |
| **Total** | **23048** | **14100** | **1052** | **0** |

En Linux x86_64 con rustc 1.97.1, `cargo test -p negu-engine --features nano
--test profiles -- --nocapture` mide los contadores deterministas al crear
el contexto. Entre 5ffb57a y esta decisión el heap de Core pasa de 63 876 a
68 083 B y Nano permanece en 26 696 B. Se guardan las salidas locales en
`benchmarks/results/adr58/`. Son contadores del asignador del motor, sin
inferir RSS ni latencia. El corpus diferencial produce 68 líneas idénticas
en QuickJS-ng, VM, LLVM y Cranelift.

## Consecuencias

Los hosts con 64 KiB de heap para Core pueden recibir OutOfMemory al iniciar.
La prueba de agotamiento durante ejecución reserva 8 KiB adicionales sobre
el pico de inicialización. Se preservan la ABI C y el control de jobs del
host. La cobertura sigue siendo parcial, particularmente en RegExp,
TypedArray y clases.
