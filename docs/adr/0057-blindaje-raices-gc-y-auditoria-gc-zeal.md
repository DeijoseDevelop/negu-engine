# ADR-0057: blindar raíces GC en VM y builtins y añadir auditoría GC-Zeal

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5 (blindaje previo a Fase 7)
- **Especificación v4.0:** §§14, 19–22

## Contexto

Un reporte externo detectó fallos al usar el resultado de `Array.prototype.map`,
apuntando a que el recolector de basura liberaba handles aún vivos.

La auditoría confirmó dos niveles del mismo defecto estructural:

1. **Causa histórica en `290eead` (ADR-0053):** en `crates/negu-vm/src/lib.rs`,
   `native::ARRAY_MAP` y `native::ARRAY_FILTER` asignaban `out` sin enraizarlo
   antes de `invoke_callback`. Si el GC se disparaba dentro del callback,
   liberaba `out`, causando `GcError::InvalidHandle -> TypeError` o reutilización
   silenciosa de la ranura de handle (ABA). En ADR-0056 (`99fa449`), ambos
   métodos migraron a `crates/negu-vm/src/sequence.rs` (`sequence_array()`),
   corrigiendo ese punto concreto.
2. **Fallos vivos en `99fa449` reproducidos bajo presión de GC (`--trace-gc`):**
   - `Array.from(a, cb)` (`stdlib1.rs`): `out`, `cs`, `item` y `val` sin
     enraizar (`TypeError` tras ciclo 1 de GC).
   - `op::MAKE_CLOSURE` (`lib.rs`): `captured`, `fn_obj`, `name_sh` y
     `proto_obj` sin enraizar entre múltiples asignaciones.
   - `Map.prototype.entries()` (`stdlib2.rs`): array contenedor y pares `[k, v]`
     sin enraizar.
   - `JSON.parse` (`negu-builtins/src/json.rs`): `parse_array`/`parse_object`
     no podían enraizar contenedores intermedios al recibir `&dyn TraceRoots`
     inmutable.
3. **Brechas adicionales detectadas por auditoría estática y `gc_zeal = 1`:**
   - `ContextRoots` y `VmRoots` (`frame.rs`) omitían `modern.module_exports`,
     `modern.last_star_import`, `last_thrown` y `active_joins`.
   - `VmContext::register_native` (`context.rs`) trazaba `&self.intrinsics` en
     lugar de `ContextRoots` y no enraizaba `func`.
   - `negu-builtins/{error,object,array,json}.rs` carecían de enraizamiento
     intermedio entre asignaciones consecutivas.
   - `negu-gc/src/heap.rs`: `concat_strings`, `alloc_object`, `define_property`,
     `set_property_attrs_checked`, `array_push` y `array_set` no incluían los
     handles propios de la operación en curso al disparar `collect`.
   - En `negu-vm`: `throw_new_error`, `construct_error` (fuga de scope),
     `OBJECT_CREATE` (fuga de scope), `sequence.rs` (`typed_static`,
     `typed_species`, `sequence_method_inner`), `stdlib1.rs` (`ctor_array`,
     `obj_descriptors`, `obj_get_own_prop_desc`, `descriptor_for`,
     `obj_get_own_prop_names`, `obj_from_entries`, `arr_splice`, `arr_concat`,
     `arr_from`, `arr_of`, `str_replace`), `stdlib2.rs` (`map_collect`,
     `set_ctor`, `set_collect`, `make_match_array`, `array_iter_next`,
     `arr_flat_map`, `proxy_revocable`, `spread_iterable_into`,
     `typed_array_ctor`, `ta_slice`, `reflect_own_keys`,
     `obj_get_own_prop_symbols`, `reflect_get_own_prop_desc`, `map_ctor`,
     `new_regexp_val`, `str_replace_regexp`, `str_match`, `match_all`,
     `json_stringify_full`, `json_serialize_val`, `json_parse_revive`,
     `internalize_json_prop`), `async_mod.rs` (`aggregate_rejection`,
     `intl_canonical_locales`, `intl_locale_ctor`, `intl_nf_ctor`,
     `intl_collator_ctor`, `intl_pr_ctor`, `intl_resolved_options`) y `aot.rs`
     (`make_closure`) dejaban handles vivos sin enraizar o filtraban raíces.

## Opciones consideradas

### Opción A: parchear solo los 4 casos reproducidos

- Menor cambio inmediato.
- No elimina la clase de defectos ni evita regresiones silenciosas por ABA en
  el resto de rutas de asignación.

### Opción B: composición `CombinedRoots` + `AllocRoots` + `gc_zeal` con cuarentena + auditoría integral

- Añade `CombinedRoots<'a>` (`#![no_std]`, cero asignaciones en heap) en
  `negu-gc` sin romper firmas públicas de `negu-builtins` ni la ABI C.
- Añade `AllocRoots` en `Heap::alloc_object` únicamente cuando va a ocurrir
  una recolección (cero coste en la ruta rápida) y protege `handle`/`value` en
  `concat_strings`, `define_property`, `set_property_attrs_checked`,
  `array_push` y `array_set`.
- Añade `gc_zeal: u32` (por defecto `0`, coste nulo desactivado) con
  cuarentena anti-ABA en `Heap::collect` cuando `gc_zeal > 0` y no existen
  `fixed_limits`, convirtiendo cualquier handle sin enraizar en
  `GcError::InvalidHandle` determinista.
- Blinda todos los sitios detectados en `negu-builtins` y `negu-vm` con
  `RootScope` cerrados en todas las salidas.

### Opción C: escaneo conservador de la pila de Rust

- Requiere `unsafe` y compromete portabilidad `no_std`/Wasm y precisión del GC
  (`AGENTS.md` §3). Descartada.

## Decisión

Se adopta la **Opción B**. Las opciones A y C quedan descartadas.

- `negu-gc` permanece `#![no_std] + alloc`, cero dependencias y cero `unsafe`.
- `negu-ffi` (ABI C `1.1.0`) y el formato `.nbc` v1.2 no sufren cambios.
- La auditoría continua queda integrada en
  `crates/negu-engine/tests/gc_rooting_zeal.rs` (`gc_zeal = 1` en pruebas
  dirigidas y `gc_zeal = 5` sobre el corpus diferencial completo de 66 casos).

## Evidencia

Entorno: Linux `x86_64`, `rustc 1.97.1`, base `99fa449`.

- **Reproducción previa en `99fa449` (`target/release/negu --trace-gc`):**
  4 fallos confirmados (`Array.from`, `MAKE_CLOSURE`, `Map.prototype.entries` y
  `JSON.parse`) y 5/7 pruebas fallidas en la primera ejecución de
  `gc_rooting_zeal` con `gc_zeal = 1` y cuarentena anti-ABA (más `str_match` y
  `json_parse_revive`/`internalize_json_prop`, `new_regexp_val`,
  `throw_new_error`, `json_serialize_val`, etc.).
- **Resultado tras el blindaje:**
  - `cargo test -p negu-engine --test gc_rooting_zeal`: **8/8 aprobadas**
    (`0.30 s`), incluyendo `differential_corpus_matches_under_gc_zeal_5` con
    salida idéntica byte a byte a `gc_zeal = 0`.
  - `cargo test -p negu-engine --features intl --test gc_rooting_zeal`:
    **9/9 aprobadas** (`0.30 s`).
  - `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
    `cargo test --workspace` y `cargo build --workspace`: **OK**.
  - `wasm32-unknown-unknown` (`--no-default-features` y features `nano`,
    `fixed-handles`, `full`, `intl`): **5/5 OK**.
  - `check-nano-symbols.sh target/release/examples/nano`: **OK**.
  - `cargo test --manifest-path backends/negu-aot/Cargo.toml --release`:
    **OK** (`differential_t0_vs_cranelift_and_llvm_all_workloads` y
    `differential_edge_cases_and_interpreter_fallback`).
  - `negu-test262 run --check-passlist conformance/regression_passlist.txt`:
    **19 434/19 434 aprobadas, 0 regresiones**.
  - `Cargo.lock` raíz: `0` entradas `source =`.
  - `unsafe`: presente únicamente en `crates/negu-ffi/src/abi.rs` y
    `backends/negu-aot/crates/negu-aot-rt/src/abi.rs` (las otras 18 menciones
    son comentarios de documentación).

## Consecuencias

- Cualquier futura ruta en `negu-vm` o `negu-builtins` que omita enraizar un
  handle vivo queda expuesta de inmediato bajo `gc_zeal = 1` con cuarentena
  anti-ABA.
- Los objetos exportados por módulos ES, `last_thrown` y `active_joins` quedan
  trazados durante cualquier ciclo de GC.
- No se modifica el comportamiento cuando `gc_zeal == 0`; las comprobaciones
  en la ruta caliente se limitan a comparar `self.gc_zeal == 0`.
- `gc_zeal` con cuarentena no recicla ranuras muertas (consumo creciente de
  índices); su uso es exclusivo de pruebas y auditorías, no de producción.
