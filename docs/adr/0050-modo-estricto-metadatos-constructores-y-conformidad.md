# ADR-0050: Modo estricto, metadatos `.name`/`.length` en constructores y errores estándar

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5–6 (consolidación previa a Fase 7)
- **Especificación v4.0:** §08, §15, §18, §20

## Contexto

La auditoría externa sobre `061a232` señaló fallos adicionales de conformidad
ES5/ES6:

1. **Metadatos ausentes en constructores nativos:** los constructores de capa
   1 y capa 2 se creaban con `heap.alloc_function` directo, por lo que
   `TypeError.name`, `TypeError.length`, `Object.name`, `Date.length`, etc.
   resultaban `undefined`. Faltaban `EvalError`, `URIError`,
   `Function.prototype.toString` y la herencia de prototipo entre
   constructores de error (`Object.getPrototypeOf(TypeError) === Error`).
2. **Receptores y `decodeURI*` permisivos:** `decodeURI("%")` lanzaba `Error`
   genérico en vez de `URIError`.
3. **Modo estricto sin aplicar:** `fn_flags::STRICT` se emitía en bytecode,
   pero ni la VM ni el compilador hacían cumplir las restricciones de
   `'use strict'` (`this === undefined`, asignación a global no declarada,
   escritura en propiedades de solo lectura/congeladas/solo-getter/primitivos,
   `delete` no configurable, `delete ident`, parámetros duplicados y
   enlaces/mutaciones de `eval`/`arguments`).

## Opciones consideradas

### Opción A: solo definir `.name`/`.length` en `TypeError` y `RangeError`

- Insuficiente: dejaba incoherentes al resto de constructores, sin
  `EvalError`/`URIError` y sin semántica `'use strict'`.

### Opción B: `alloc_native_fn`, `EvalError`/`URIError` en `ModernIntrinsics` y aplicación estricta en VM/compilador

- Extraer `alloc_native_fn` / `alloc_native_fn_with_atom` reutilizando
  `DefNativeRoots` (`length`/`name` configurables, no escribibles, no
  enumerables) y sustituir todas las llamadas directas a `heap.alloc_function`
  en `crates/negu-builtins/src/{lib.rs, layer2.rs, intl.rs}`.
- Añadir `JsErrorKind::{EvalError, URIError}` con sus prototipos en
  `ModernIntrinsics` (sin tocar `Intrinsics` ni la tabla de capa 2 de Nano),
  fijar el prototipo de los subtipos de error al constructor `Error`, añadir
  `Function.prototype.toString` y emitir `URIError` desde `decodeURI*`.
- Hacer cumplir `fn_flags::STRICT` en la VM (`STORE_GLOBAL`, `SET_PROP`,
  `SET_ELEM`, `DEL_PROP`, `DEL_ELEM`, `write_prop_cached`, `slow_set_elem` y
  `op::CALL` pasando `undefined` con fallback `global_obj` solo en modo
  sloppy) leyendo la bandera dentro de cada helper para preservar las firmas
  con `negu-aot` (más chequeo explícito en `aot::store_global`).
- Hacer cumplir en `codegen.rs` las restricciones de tiempo de compilación:
  `delete` sobre identificador, parámetros duplicados (en modo estricto y
  arrows) y enlaces/asignaciones/actualizaciones de `eval`/`arguments`.

### Opción C: posponer hasta Fase 7

- Descartada: el modo estricto y la identidad básica de errores/constructores
  son requisitos previos para avanzar carpetas enteras de Test262.

## Decisión

Se adopta la **Opción B**. Los literales octales heredados (`077`) ya no son
aceptados por `lexer.rs`, por lo que no requirieron cambios adicionales.

## Evidencia

Nuevas pruebas en `crates/negu-engine/tests/semantics_regression.rs`:

- `builtin_metadata_error_subtypes_and_strict_receivers`: verifica `.name` y
  `.length` en `TypeError`, `RangeError`, `EvalError`, `URIError`, `Object`,
  `Array`, `Date`, `Map`, `Promise`, `instanceof Error`,
  `Object.getPrototypeOf(TypeError) === Error`, `Function.prototype.toString`,
  `decodeURI("%")` → `URIError` y receptores inválidos en
  `Number`/`Boolean`/`Function`.
- `strict_mode_enforces_runtime_and_compile_time_rules`: verifica `this` en
  sloppy vs. estricto, `ReferenceError` en global no declarada, `TypeError`
  en objeto congelado, getter-only, `delete` no configurable, primitivo y
  arreglo congelado, además de `SyntaxError` para `delete x`, parámetros
  duplicados y enlaces/asignaciones a `eval`/`arguments`.

La matriz completa de verificación (`fmt`, `clippy -D warnings`,
`test --workspace`, `embedder_safety` release, `nano,full,fixed-handles`,
3 modos `wasm32`, `build --workspace` y `backends/negu-aot`) se ejecuta antes
del commit.

## Consecuencias

- Todos los constructores nativos exponen `.name` y `.length` conforme a
  ECMA-262 y los subtipos de `Error` heredan del constructor `Error`.
- `'use strict'` se aplica tanto en compilación como en ejecución (VM y AOT).
- `EvalError` y `URIError` viven en `ModernIntrinsics`, preservando el
  aislamiento de Nano. Cero dependencias nuevas y cero `unsafe` añadido.
