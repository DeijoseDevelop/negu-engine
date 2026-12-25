# ADR-0021: Conformidad ECMAScript Capa 1, `ToPrimitive` y descriptores/accesores

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5
- **Especificación v4.0:** §§10, 15, 20, 21, 22

## Contexto

La línea base `tc39/test262` de Fase 3 (`ADR-0015`) reveló causas raíz
sistemáticas detrás de gran parte de los fallos en los 17 directorios base:

- `Boolean` no estaba registrado en el objeto global (`0 / 49`).
- `Object`, `Array`, `String` y `Number` eran objetos ordinarios en vez de
  constructores/funciones invocables con `.prototype.constructor` y envoltorios
  primitivos.
- Faltaban `get`/`set` en literales de objeto y `Object.defineProperty` /
  `getOwnPropertyDescriptor` / `freeze` / `seal`.
- Los `TypeError` semánticos (p. ej. `null.foo`) no se podían capturar con
  `try`/`catch`, y no existía coerción `ToPrimitive` (`.valueOf`/`.toString`).
- Faltaban globales y métodos comunes de `Array`, `String`, `Function` y
  `Math` (`#![no_std]`).

## Opciones consideradas

### Opción A: `ObjectKind::{PrimitiveWrapper, BoundFunction, Accessor}` + `ShapeTable::alloc_shape`

- Mantiene `Shape` compacto usando `PropertyAttrs::ACCESSOR` y guardando el
  par `{ getter, setter }` en `ObjectKind::Accessor`.
- Añade `ShapeTable::alloc_shape` para crear shapes derivadas en
  `seal`/`freeze`/`define_property` sin mutar nunca entradas cacheadas en
  `proto_roots` (`ADR-0015`).
- En T1 (`ADR-0020`), las ICs comprueban `!desc.attrs.is_accessor()` y
  `o.extensible`, y delegan siempre los accesores al camino de invocación JS.
- Implementa funciones trascendentes de `Math` en `#![no_std]` puro sin
  `libm` externo.

### Opción B: almacenar `getter`/`setter` dentro de cada `PropertyDescriptor`

- Incrementaría sustancialmente el tamaño en memoria de cada entrada de `Shape`
  para el 99% de propiedades de datos que no son accesores.

## Decisión

Se adopta la **Opción A**:

1. Constructores/callables reales `Object`, `Array`, `String`, `Number` y
   `Boolean` (con `ObjectKind::PrimitiveWrapper`), más `Function.prototype.bind`
   (`ObjectKind::BoundFunction`).
2. Globales coercitivas `isNaN`, `isFinite`, `parseInt`, `parseFloat`,
   `encodeURI`, `decodeURI`, `encodeURIComponent`, `decodeURIComponent`.
3. `Object.{defineProperty, defineProperties, getOwnPropertyDescriptor,
   getOwnPropertyNames, entries, fromEntries, freeze, isFrozen, seal,
   isSealed, preventExtensions, isExtensible}`, `Object.prototype.{propertyIsEnumerable,
   isPrototypeOf}`, y `get`/`set` en literales de objeto vía `op::DEF_METHOD`.
4. `Runner::to_primitive` (activado solo cuando un operando es objeto, cero
   coste en `Int32`/`Float64`) y `TypeError`s semánticos capturables en
   `GET_PROP`/`SET_PROP`.
5. Métodos extendidos de `Array`, `String` y `Math` (`sin`, `cos`, `tan`,
   `asin`, `acos`, `atan`, `atan2`, `exp`, `expm1`, `log`, `log1p`, `log2`,
   `log10`, `cbrt`, `hypot`, `fround`, `sinh`, `cosh`, `tanh`), aislados en
   `crates/negu-vm/src/stdlib1.rs`.

## Evidencia

Verificado en `crates/negu-engine/tests/phase5_es_core.rs` en ambos niveles
(`T0` y `T1`), más los 5 comandos obligatorios de `AGENTS.md` §6,
`negu-engine --no-default-features` y `wasm32-unknown-unknown`. El impacto
cuantitativo sobre `tc39/test262` se medirá en el cierre formal de Fase 5
(`ADR-0025`).

## Consecuencias

- Se corrigen las brechas estructurales de Capa 1 manteniendo `#![no_std]`,
  cero dependencias externas y cero `unsafe`.
- `ShapeTable::proto_roots` queda protegido contra mutación accidental gracias
  a `ShapeTable::alloc_shape`.
- Las ICs T1 permanecen semánticamente fieles en presencia de accesores y
  objetos congelados/sellados.
