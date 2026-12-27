# ADR-0064: implementar `new.target` y subclases de `Array`, `Map` y `Set`

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Auditoría prioritaria (AU3-B, previa a Fase 7)
- **Especificación v4.0:** §§7, 9, 10, 14, 18

## Contexto

La auditoría inicial reprodujo dos carencias clave para bibliotecas modernas y clases ES6 (lote AU3-B):

1. **AU3.3 (`new.target`):** el parser rechazaba `new.target` con `SyntaxError: token inesperado en expresión: Dot`, y `CallFrame` no transportaba el constructor objetivo (`new_target`) a través de `CONSTRUCT`, `CONSTRUCT_SPREAD`, `Reflect.construct` ni arrow functions.
2. **AU3.7 (`extends Array`, `extends Map`, `extends Set`):** `ExprKind::SuperCall` emitía `CALL_METHOD` sobre un `this` pre-asignado como objeto ordinario en lugar de construir con `new.target`. Además, `ctor_array`, `map_ctor`, `set_ctor`, `construct_error` y otros constructores integrados ignoraban el prototipo derivado de `new.target`; `Map` y `Set` solo aceptaban `Array` como argumento inicial y permitían llamarse sin `new`.

## Opciones consideradas

### Opción A: emular `super()` con `CALL_METHOD` y asignar prototipo después

- No preserva el estado interno (ranura exótica `Array`, `Map`, `Set`, `TypedArray`, `Promise`, etc.) ni impide leer `this` antes de `super()`.
- Descartada.

### Opción B: opcodes aditivos `LD_NEW_TARGET` / `SUPER_CALL` / `SUPER_CALL_SPREAD` y `fn_flags::DERIVED_CTOR`

- **Bytecode (`negu-bytecode`):** añadir `op::LD_NEW_TARGET = 0x7B` (`NONE`), `op::SUPER_CALL = 0x7C` (`REG_REG_CNT`: `callee`, `new_target`, `argc`), `op::SUPER_CALL_SPREAD = 0x7D` (`REG_REG`, con `new_target` en `acc`), y `fn_flags::DERIVED_CTOR = 1 << 8` (bits `0..=7` ya ocupados hasta `ASYNC = 1 << 7`). No se exige bandera moderna, por lo que Nano también soporta `new.target` y `extends Array`. Se mantiene compatibilidad hacia atrás con `.nbc` v1.0/v1.1/v1.2.
- **Compilador (`negu-compiler`):** añadir `ExprKind::NewTarget` y `in_non_arrow_fn` en `Parser` (permite `new.target` dentro de arrows contenidos en una función o constructor y lo rechaza en nivel global / arrow top-level); `captures_new_target` y `reference_new_target` en `hir.rs` (también invocado desde `SuperCall`); celda `\0new_target` y celda `\0this` inicializada con `LD_HOLE` en constructores derivados que capturan `this` (con `emit_derived_ret_load` antes de `RET` para soportar `() => super()` incluso dentro de `finally` o cierre de `for..of`); `FinallyEntry::close_iter_reg` para cerrar iteradores de `for..of` síncrono en `return`/`break`/`continue`; extracción de `emit_for_in_of` y `emit_chain_expr` (`#[inline(never)]`) para mantener marcos de pila de debug bajo `1 MiB`.
- **VM (`negu-vm`):** añadir `new_target`, `is_derived_ctor` y `super_pending` a `CallFrame` (trazados en `VmRoots` y preservados en `deopt.rs`); `native_new_target` guardado/restaurado y enraizado por llamada nativa para seguridad GC y reentrada; helper `get_proto_from_new_target` aplicado a funciones bytecode, `Array`, `Map`, `Set` (exigiendo `new` e iterable arbitrario), `Error`/`AggregateError`, `WeakMap`, `WeakSet`, `WeakRef`, `ArrayBuffer`, `DataView`, `SharedArrayBuffer`, `TypedArray`, `Date`, `RegExp`, `Object`, `String`, `Number`, `Boolean`, `Function` y `Promise`. `op::LD_THIS` y `op::RET` lanzan `ReferenceError` si `this` sigue en `Value::HOLE` y `TypeError` si un constructor derivado devuelve un primitivo no `undefined`.
- **AOT (`negu-aot-mir`):** delegar `LD_NEW_TARGET`, `SUPER_CALL`, `SUPER_CALL_SPREAD` y funciones con `DERIVED_CTOR` (`FallbackReason::DerivedCtor`) al intérprete embebido para conservar paridad exacta.

## Decisión

Se adopta la **Opción B**.

## Evidencia

- **Reproducción previa (`audit_au3`):** `au3_3_new_target` y `au3_7_extends_array_map_set` fallaban (`0/2`: `SyntaxError: token inesperado en expresión: Dot` y `TypeError` en `extends Array`).
- **Después:**
  - `audit_au3` `7/7` en debug (pila `1 MiB`), `deopt_contract` `3/3` (`--features nano,full`), `gc_rooting_zeal` `9/9`.
  - Nano aislado (`--no-default-features --features nano --example nano`) + `check-nano-symbols.sh` sin símbolos fugados y ejecución de bytecode con `new.target` y `extends Array`: `true,true,true,true,2,9`.
  - **Regresiones Test262 detectadas y resueltas antes de cerrar:** primera corrida `23028/23048` (16 `subclass-*` sin `get_proto_from_new_target` y 4 arrow `super()`); segunda corrida `23047/23048` (`derived-class-return-override-for-of-arrow.js`, resuelto cerrando `for..of` vía `FinallyEntry::close_iter_reg`); corrida final **`23048/23048 aprobadas, 0 regresiones`**.
  - **Diferencial de 3 vías (`tests/differential/corpus.js`, sección 30 `au3b_core`, `72` líneas):** `0 B` de diferencia entre `quickjs-ng v0.19.0`, `negu run --tier t0`, `negu run --tier t1` y `negu build --target native`.
  - **AOT (`backends/negu-aot` release):** `differential_aot` `2/2`, `negu-aot-mir` `2/2`.
  - Las 5 puertas de `AGENTS.md §6` en verde (`fmt`, `clippy -D warnings`, `test --workspace`, `wasm32`, `build --workspace`).

## Consecuencias

- `new.target` funciona de forma consistente en llamadas, construcción, herencia, arrows y `Reflect.construct`, tanto en Core/Full como en Nano.
- `extends Array`, `extends Map`, `extends Set`, `extends Error` y los constructores integrados principales preservan prototipo derivado y estado interno; `Map()` y `Set()` sin `new` lanzan `TypeError` y aceptan cualquier iterable.
- `for..of` síncrono ahora cierra el iterador al salir abruptamente con `return`/`break` (o `continue` a etiqueta externa).
- Los 3 nuevos opcodes añaden 3 bytes de tabla de despacho; `ObjectKind` permanece en `16 B` y no cambia la ABI C.
