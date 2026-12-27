# ADR-0061: corregir array length, resolución de globales e iterables en Array.from

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Auditoría prioritaria (AU1, previa a Fase 7)
- **Especificación v4.0:** §§7, 9–11, 14, 19–22

## Contexto

La auditoría inicial (`benchmarks/results/a1-baseline-9cbfc31/audit-repro-before.json`) reprodujo tres defectos silenciosos frente a ECMA-262 y `quickjs-ng v0.19.0`:

1. `var a = [1, 2, 3]; a.length = 0; print(a.length)` imprimía `3` y mantenía `0 in a === true`. El camino de escritura de propiedades trataba `length` en arrays como una propiedad ordinaria (e incluso era elegible para IC T1 y `aot::set_prop`).
2. `print(noExiste)` imprimía `undefined` sin lanzar `ReferenceError` porque `LOAD_GLOBAL` delegaba en `read_prop_cached`, que devolvía `undefined` ante propiedades ausentes en `global_obj`.
3. `Array.from(new Set([1, 2, 2])).length` devolvía `0` porque `Set.prototype`, `Map.prototype` y `String.prototype` carecían de `[Symbol.iterator]`, sus métodos `keys`/`values`/`entries` devolvían arrays planos en lugar de iteradores reales y `arr_from` solo comprobaba `try_custom_iter` cuando `src.is_object()`.

Al corregir `LOAD_GLOBAL` aparecieron además tres defectos preexistentes enmascarados por la devolución silenciosa de `undefined`: `delete ident` no estricto emitía `LOAD_GLOBAL`, `super.prop`/`super[k]` en métodos sin `\0super_proto` emitía `LOAD_GLOBAL("\0super_proto")` y `hir.rs` no marcaba `reference_this()` en `SuperMember`/`SuperIndex` para flechas léxicas dentro de métodos.

## Opciones consideradas

### Opción A: parches puntuales en `stdlib1.rs` y `op::SET_PROP`

- Añadir casos ad hoc solo para `Array.length = 0`, `Array.from(Set)` y una comprobación en `LOAD_GLOBAL`.
- Descartada: dejaría desprotegidos `SET_ELEM` con clave calculada `"length"`, `Reflect.set`, `Object.defineProperty`, truncado con índices no configurables, `writable: false`, `inline_store`, `aot::set_prop` e invalidación de ICs al borrar globales.

### Opción B: semántica unificada en heap, VM, capa 2, AOT y compilador

- Compactar `HeapObject` sustituyendo `is_proto: bool` y `extensible: bool` por `flags: u8` (`OBJ_FLAG_EXTENSIBLE`, `OBJ_FLAG_IS_PROTO`, `OBJ_FLAG_ARRAY_LEN_READONLY`) sin aumentar el tamaño de `HeapObject` ni `ObjectKind` (`<= 16 B`).
- Implementar `ArrayStorage::set_len` y `Heap::array_set_length` (ECMA-262 §10.4.2.4) y redirigir todas las escrituras a `length` en arrays (propiedad, clave calculada, `Object.defineProperty`, `Reflect.set`, omitiendo ICs T1/AOT).
- Implementar `Runner::load_global_cached` para distinguir propiedad existente con valor `undefined` frente a referencia no resuelta (`ReferenceError`), invalidar `proto_epoch` en `Heap::delete_property`, mantener `typeof noExiste === "undefined"` y preservar `CHECK_TDZ` incluso bajo `typeof`.
- Instalar `[Symbol.iterator]` en `Set.prototype`, `Map.prototype` y `String.prototype`, convertir `Map.prototype.{keys,values,entries}` y `Set.prototype.{keys,values,entries}` en iteradores reales trazados por GC y dar prioridad al protocolo iterable sobre `length` en `Array.from`.
- Corregir `delete ident` no estricto, `emit_load_super_target` y `reference_this()` en `SuperMember`/`SuperIndex`.

### Opción C: posponer hasta reescritura de runtime

- Descartada: los tres defectos producen resultados silenciosamente erróneos en código ordinario y contaminan cualquier medición posterior.

## Decisión

Se adopta la **Opción B**. Quedan explícitamente descartados los parches aislados y el cacheo en IC T1/AOT de escrituras sobre `length` de arrays. `Heap::delete_property` incrementa `proto_epoch` en todo borrado que cambia la shape para evitar hits obsoletos de `LOAD_GLOBAL` sobre propiedades globales eliminadas.

## Evidencia

- **Pruebas dedicadas:** `crates/negu-engine/tests/audit_au1.rs` falló 0/3 antes de la corrección por las tres causas documentadas y pasó 3/3 en T0 y T1 tras aplicarla (truncado y ampliación sin resurrección, array disperso, clave calculada, IC caliente en objeto plano seguido de array, `RangeError` en longitudes inválidas, índice no configurable, `length` `writable: false`, recolección GC tras truncar, `ReferenceError` antes de invocar `print`, `typeof` en no declarada y TDZ, invalidación tras `delete globalThis.x`, `Array.from` sobre `Set`/`Map`/iterables con `length` contradictorio/cierre en excepción/Unicode y GC en callback).
- **GC-Zeal:** `gc_rooting_zeal` 9/9 aprobadas.
- **Nano aislado (`--no-default-features --features nano`):** `benchmarks/experiments/check-nano-symbols.sh` sin símbolos fugados de T1 ni capa moderna; AU1.1 imprimió `0 false` (`rc=0`) y AU1.2 devolvió `ReferenceError: noExiste is not defined` (`rc=1`).
- **AOT (LLVM y Cranelift):** suite `backends/negu-aot` completa aprobada (`differential_aot`: 2/2).
- **Diferencial de 3 vías (`tests/differential/corpus.js`, 69 líneas con sección 28 AU1):** `diff -u` de `0 B` entre `quickjs-ng v0.19.0`, `negu run --tier t0`, `negu run --tier t1` y `negu build --target native`.
- **Ratchet Test262:** `conformance/regression_passlist.txt` `23048/23048` aprobadas, `0` regresiones (tras resolver los 11 casos preexistentes desenmascarados por `LOAD_GLOBAL`).
- **Puertas §6:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown` y `cargo build --workspace` en verde bajo `scripts/limit-load.sh`.

## Consecuencias

- Las escrituras a `array.length` truncan y liberan referencias al GC, amplían con huecos y respetan `writable: false` y elementos no configurables sin pasar por ICs inseguras.
- Los identificadores globales inexistentes fallan con `ReferenceError` antes de invocar llamadas envolventes, igual en T0, T1, Nano y AOT.
- `Set`, `Map` y `String` exponen iteradores reales con `[Symbol.iterator]`, mejorando compatibilidad con `Array.from`, `for..of` y spread.
- `HeapObject` sustituye dos `bool` por un campo `flags: u8`, habilitando `OBJ_FLAG_ARRAY_LEN_READONLY` sin incrementar el tamaño del objeto ni de `ObjectKind`.
- Impacto en ABI C y formato `.nbc`: nulo (sin cambios de layout ni de opcodes).
