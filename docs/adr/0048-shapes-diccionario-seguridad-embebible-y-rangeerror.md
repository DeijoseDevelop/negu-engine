# ADR-0048: Shapes diccionario O(1)/O(log n), blindaje de recursión/OOM y `RangeError` atrapable

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5–6 (consolidación previa a Fase 7)
- **Especificación v4.0:** §08, §15, §18, §20

## Contexto

La auditoría externa sobre `061a232` expuso tres fallos críticos para un motor
embebible:

1. **Regresión `O(n³)` en `ShapeTable::transition_add`:** con 8 000
   declaraciones `var` globales o propiedades sobre un objeto, el motor pasó de
   ~0,3 s a >30 s porque cada inserción en modo diccionario clonaba todo el
   `Vec<PropertyDescriptor>` y escaneaba linealmente los slots libres.
2. **Caídas del proceso o evasión de límites de memoria:**
   - `var a = [1]; a.push(a); a.join()` abortaba por recursión en
     `ops::to_string_lossy`.
   - `a.flat(Infinity)` sobre un arreglo cíclico crecía la pila auxiliar sin
     límite bajo `--heap-limit 16M` (intentando reservar gigabytes).
   - Cadenas largas de `.bind()` desbordaban la pila nativa al desenvolver
     `BoundFunction` recursivamente.
   - Cadenas largas `1+1+...+1` desbordaban el stack en `hir`, `codegen` y el
     `Drop` recursivo por defecto de `ast::Expr`/`Stmt`, mientras que `(`/`!`
     anidados no invocaban `Parser::enter`/`leave`.
3. **Desbordamiento de pila no atrapable:** `max_call_depth` y
   `max_native_depth` retornaban `VmError::StackOverflow` como error de motor
   irrecuperable en lugar de un `RangeError` atrapable con `try/catch`
   (y `async function* g(){ yield* g(); }` no propagaba el rechazo).

## Opciones consideradas

### Opción A: parche mínimo `used = vec![false; n + 1]` en `shape.rs`

- Baja el coste de búsqueda de slot de `O(n²)` a `O(n)` por inserción, pero
  mantiene el clonado `O(n²)` de `properties` y la creación de una `Shape`
  nueva por cada propiedad añadida en modo diccionario.

### Opción B: `next_slot` + `free_slots` + `dict_index` con mutación in-place y blindaje integral de pila/OOM

- Las shapes en modo diccionario (no compartidas en `transitions` ni
  `proto_roots`) se mutan *in-place* con `next_slot`, pila `free_slots` y un
  índice `BTreeMap<AtomId, usize>`.
- `delete_property`, `define_property`, `freeze`, `seal` y `set_prototype`
  siguen asignando un `ShapeId` nuevo, manteniendo válidas las ICs `GetIc::Own`
  (los slots existentes nunca se mueven al insertar).
- `record_get_proto` se omite cuando la shape receptora es diccionario para no
  servir una caché de prototipo obsoleta tras insertar una propiedad propia.
- `join`, `flat`, `.bind()`, `Drop` de AST, `hir::visit_expr` y espinas
  izquierdas en `codegen` pasan a ser iterativos o acotados con presupuesto,
  interrupciones y límite de heap.
- Los desbordamientos de pila JS y de profundidad nativa/proxy se convierten en
  `RangeError("Maximum call stack size exceeded")` atrapable mediante
  `throw_new_error`; en `step_custom_iter`, una promesa rechazada propaga el
  rechazo al generador asíncrono (`yield*`).

### Opción C: posponer hasta Fase 7

- Descartada: las regresiones de rendimiento y los aborts del proceso
  invalidan el contrato de motor embebible seguro.

## Decisión

Se adopta la **Opción B**. `Error::StackOverflow` se conserva en la API
pública por compatibilidad, pero el motor ahora emite `RangeError` atrapable
para desbordamientos de pila JS, de `Proxy`, de callbacks nativos, de
`flat(Infinity)` y de cadenas excesivas de `.bind()`.

En `parser.rs`, `MAX_PARSE_DEPTH` queda en `32` en `debug` (para respetar hilos
con pila nativa de `1 MiB` sin optimizar) y `128` en `release`. En
`ARRAY_JOIN` sobre un arreglo que se contiene a sí mismo, se devuelve `""` en
el ciclo (nota de ECMA-262 §23.1.3.15), produciendo `"1,"` sin abortar.

## Evidencia

Suite `crates/negu-engine/tests/embedder_safety.rs` en hilos de `1 MiB` (esta
máquina Linux):

- Debug (`cargo test -p negu-engine --test embedder_safety`): `4 passed; 0 failed`
  en `0,33 s`.
- Release (`cargo test --release -p negu-engine --test embedder_safety`):
  `4 passed; 0 failed` en `0,06 s`.
- Incluye `eight_thousand_globals_and_properties_stay_fast` (8 000 `var`
  globales + 8 000 propiedades de objeto), `a.join()` cíclico,
  `a.flat(Infinity)` cíclico bajo `heap_limit = 16 MiB`, `try/catch` de
  recursión infinita, 50 000 `.bind()`, `1+1+...+1` (10 000 términos),
  500 `(`, `!` e `if(true)` anidados y `async function* g(){ yield* g(); }`
  rechazando con `RangeError` (paridad con QuickJS-ng v0.19.0).
- `negu-runtime::shape::tests::dictionary_shape_adds_and_reuses_slots_in_place`
  valida `table.len() == DICT_THRESHOLD + 1` tras 8 000 inserciones y
  reutilización de `free_slots`.

## Consecuencias

- Las inserciones y búsquedas en objetos grandes y en el ámbito global pasan a
  `O(log n)` amortizado con memoria lineal en lugar de cuadrática/cúbica.
- El proceso embebido no aborta ante ciclos en `join`/`flat`, `.bind()`
  encadenados, expresiones binarias largas, sintaxis profundamente anidada ni
  `async function*` recursivos.
- Las pruebas `embedder_safety`, `phase3_conformance` y `phase4_host` pasan a
  verificar `Error::UncaughtException { name: "RangeError", .. }`.
- Sin impacto en el aislamiento de Nano ni en el tamaño de `ObjectKind`
  (≤ `16 B`). Cero dependencias nuevas y cero `unsafe` añadido.
