# ADR-0045: Builtins esenciales, `super`, herencia estática, subclases de `Error` y `error.stack`

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Autoría:** equipo de Negu Engine

## Contexto

Tras resolver los defectos de compilador y runtime de `ADR-0044`, seguían
abiertos los errores reportados en la biblioteca estándar base y en herencia de
clases:

1. `Number.prototype.toString(radix)` ignoraba el argumento `radix`, de modo
   que `(255).toString(16)` devolvía `"255"`.
2. `String.prototype.replace` / `replaceAll` no expandían secuencias `$1`,
   `$&`, `$$`, `` $` ``, `$'` ni `$<name>`, `replaceAll` con `RegExp` no global
   no lanzaba `TypeError` y `String.prototype.split(re, limit)` omitía grupos
   de captura e ignoraba `limit`.
3. `JSON.stringify` ignoraba `toJSON`, `replacer` y `space`, y serializaba
   funciones en objetos como `null` en vez de omitirlas.
4. No existía sintaxis `super(...)`, `super.prop` ni `super[key]`, ni
   herencia estática en `class B extends A {}`, por lo que
   `class X extends Error` fallaba y `Error` perdía `message`, `name` o
   `stack`. Además `JsErrorKind::ReferenceError` caía al prototipo base
   `error_proto` y los prototipos de `Error` carecían de `name`/`message`/
   `constructor`.

## Opciones consideradas

1. **Parches mínimos en `negu-builtins` sin soporte sintáctico de `super`:**
   - Ventaja: menos cambios en `negu-compiler`.
   - Coste: mantiene rotas las subclases de `Error` y de clases ES6 con
     `extends`.
2. **Completar los builtins afectados (`number`, `replace`/`split`,
   `JSON.stringify`), añadir `super`/herencia estática sobre celdas existentes
   y poblar `error.stack` / subclases de `Error` en `negu-vm`:**
   - Ventaja: cero opcodes nuevos y cero cambios al formato `.nbc`; preserva
     `#![no_std]`, `Compact64`, `ObjectKind` (16 B) y el perfil Nano.
   - Coste: lógica `JSON.stringify` con callbacks en `negu-vm/src/stdlib2.rs` y
     enlace interno de `"\0super"` / `"\0super_proto"` en `codegen.rs`.

## Decisión

Se adopta la **opción 2**:

- **`Number.prototype.toString(radix)`:** `negu_builtins::number::to_string_radix`
  (`2..=36`, `RangeError` fuera de rango, `NaN`, `±Infinity`, `±0`, negativos y
  fracciones acotadas por precisión IEEE-754); `native::NUMBER_TO_STRING`
  desenvuelve `PrimitiveWrapper` y valida el receptor.
- **`String.prototype.replace`/`replaceAll`/`split`:** helper compartido
  `expand_replacement_utf16` (`$$`, `$&`, `` $` ``, `$'`, `$1`–`$99`,
  `$<name>`) usado en `str_replace` (texto literal y callback) y en
  `str_replace_regexp` (incluyendo `TypeError` si `replaceAll` recibe `RegExp`
  no global); `str_split_regexp` emite grupos `captures[1..]` y respeta
  `limit` (incluyendo `limit === 0`).
- **`JSON.stringify(value, replacer, space)`:** `Runner::json_stringify_full`
  implementa `toJSON(key)`, `replacer` función o array, `space` numérico
  (`0..=10`) o cadena (hasta 10 unidades UTF-16), omisión de
  `undefined`/`Symbol`/funciones en objetos (`undefined` en raíz, `"null"` en
  arrays), desenvolvimiento de `PrimitiveWrapper` y límites de ciclo/
  profundidad; en Nano se conserva la ruta ligera `negu_builtins::json::stringify`
  (ahora omitiendo también funciones en objetos).
- **`super` y herencia estática:** se añade `TokenKind::Super` y las variantes
  AST `SuperCall`/`SuperMember`/`SuperIndex`; `emit_class` crea celdas
  `"\0super"` y `"\0super_proto"`, fija `SET_PROTO` tanto en `proto_reg` como
  en `ctor_reg` (herencia estática), sintetiza constructor derivado
  `constructor(...__negu_super_args) { super(...__negu_super_args); }` cuando
  no existe constructor explícito y resuelve `super.prop`/`super[key]` con
  `this` como receptor.
- **`Error`, subclases y `error.stack`:** `error::create` mapea
  `ReferenceError` a `reference_error_proto` y define `name`/`message` no
  enumerables; los prototipos de `Error` declaran `name`, `message: ""` y
  `constructor`; `ERROR_CTOR..REF_ERROR_CTOR` inicializan `message` y `stack`
  directamente sobre `this` cuando es subclase de `Error` (`th != global_obj`
  e `instance_of(th, error_proto)`); `throw_new_error` también adjunta `stack`
  no enumerable usando `Runner::format_error_stack`; `ERROR_TO_STRING` lee
  `this.name` y `this.message` según ECMA-262 §20.5.3.4.

## Evidencia

Los casos añadidos en `crates/negu-engine/tests/semantics_regression.rs`
cubren `Number.prototype.toString(radix)` (bases `2..=36`, negativos,
fracciones, `new Number`, `RangeError`), `replace`/`replaceAll`/`split` con
`$1`/`$&`/`$$`/`` $` ``/`$'`/`$<name>`/callbacks/grupos/límite,
`JSON.stringify` (`toJSON`, `replacer`, `space`, omisión de funciones),
`super` de instancia y estático, constructor derivado sintetizado,
`class CustomError extends Error`, `DefaultErr extends Error` y `error.stack`.
La verificación completa de workspace, perfiles, `wasm32` y `backends/negu-aot`
se ejecuta antes del commit; el impacto en Test262 se mide en `ADR-0047`.

## Consecuencias

- **Más fácil:** ejecutar código real que dependa de subclases de `Error`,
  stack traces, formateo hexadecimal, reemplazos con grupos y `JSON.stringify`
  legible.
- **Más difícil:** `emit_class` mantiene dos celdas ocultas (`"\0super"` y
  `"\0super_proto"`) por clase derivada.
- **Límites conocidos:** `?.`, asignación destructuring (`[a,b]=[b,a]`),
  tagged templates, `Date` y drenado automático de `poll_jobs` en `negu run`
  se implementan en `ADR-0046`.
