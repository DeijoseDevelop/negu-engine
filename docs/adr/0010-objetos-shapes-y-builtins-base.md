# ADR-0010: Modelo de objetos, shapes, arrays y builtins base de capa 1

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 2
- **Especificación v4.0:** secciones 15, 20, 23, 24

## Contexto

La puerta de salida de la Fase 2 exige objetos con shapes, almacenamiento
de arrays y builtins base de capa 1 (`Object`, `Function`, `Array`,
`String`, `Number`, `Math`, `Error`, `JSON`) conectados a `negu-gc`
(`ADR-0009`), `JsString`/`AtomTable` (`ADR-0008`), `handle_raw` (`ADR-0006`)
y `Compact64` (`ADR-0005`).

## Opciones consideradas

### Opción A: `Shape` con árbol de transiciones + `INLINE_SLOTS = 4` + capa 1 acotada (adoptada)

- Hasta `4` slots de propiedades almacenados inline en `HeapObject`;
  desbordamiento en `Option<Box<[Value]>>`; paso automático a modo
  diccionario en `DICT_THRESHOLD = 64`.
- `ArrayStorage` con tres representaciones y transición automática:
  `UnboxedI32` (4 B/elem, evidencia de `ADR-0006`) → `Compact64` → `Sparse`
  (`len > 1024` y densidad `< 25%`).
- `Array.prototype.sort` usa `&mut dyn FnMut` para evitar clonación por
  monomorfización (`ADR-0007`).
- Builtins base (`negu-builtins`): `Object`, `Function` (prototipo),
  `Array`, `String`, `Number`, `Math` (sin `Math.random`), `Error` y `JSON`
  con límite de profundidad (`256`), detección de ciclos y presupuesto.

### Opción B: mapas hash por objeto sin shapes

- Implementación más simple a corto plazo.
- Descartada: penaliza localidad de caché, duplica memoria por objeto y
  bloquea las inline caches de T1.

### Opción C: posponer `JSON.parse` / `JSON.stringify` a Fase 3

- Descartada: `JSON` no requiere parser ECMAScript completo, es clave para
  cargas reales y ejercita conjuntamente shapes, strings, arrays, GC y
  límites de presupuesto/OOM.

## Decisión

1. Adoptar la Opción A en `negu-runtime/src/shape.rs`,
   `negu-gc/src/heap.rs` y `negu-builtins`.
2. Excluir explícitamente `eval`/`new Function` (Fase 3), `Math.random`
   implícito (§20) y `RegExp`/`Promise`/`Map`/`Set`/`Intl` (capa 2/3).
3. Conectar `negu-bytecode`, `negu-vm` y `negu-engine` con opcodes de
   acumulador mínimos para ejercitar objetos, arrays, strings y GC de forma
   end-to-end sin adelantar el frontend ni el contenedor `.nbc` de Fase 3.

## Evidencia

Validación funcional en `crates/negu-gc/tests/gc_stress.rs` y
`crates/negu-engine/tests/phase2_integration.rs` (más la verificación
`no_std` en `wasm32-unknown-unknown` y tests sin `compiler`).

## Consecuencias

- Más fácil: construir el compilador y el verificador `.nbc` en Fase 3
  sobre shapes, átomos, strings, GC y builtins ya probados.
- Más difícil: `Object.defineProperty` con accesores (`getter`/`setter`) y
  `Proxy` quedan para Fase 3/5.
- Impacto en perfiles: `negu-builtins` cuelga de `negu-gc`/`negu-runtime`,
  sin acoplarse nunca al compilador (`AGENTS.md` §3).
