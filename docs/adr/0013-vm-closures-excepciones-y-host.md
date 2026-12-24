# ADR-0013: Modelo de ejecución T0, closures, excepciones y capacidades del host

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 3
- **Especificación v4.0:** secciones 10, 11, 15, 18, 19 y 20

## Contexto

Con el formato `.nbc` verificable (`ADR-0011`) y el frontend ECMAScript
(`ADR-0012`) disponibles, `negu-vm` necesitaba evolucionar desde la ejecución
plana de un `Program` en memoria hacia una VM T0 completa capaz de ejecutar
múltiples `CallFrame`s, closures con estado mutable compartido, excepciones
`try`/`catch`/`finally`, builtins de capa 1 invocables desde JS y capacidades
inyectadas explícitamente por el host.

## Opciones consideradas

### Opción A: `UpvalueCell` en heap GC + pila plana de `CallFrame`s (adoptada)

- Las variables capturadas se promueven a `ObjectKind::Upvalue(Value)` en
  `negu-gc`; las no capturadas permanecen como registros puros.
- Cero punteros a la pila, cero `unsafe`, trazado O(1) en mark-and-sweep y
  unwinding sin necesidad de cerrar *upvalues* manualmente.
- La tabla de excepciones en `.nbc` busca el handler más interno; los bloques
  `finally` preservan `PendingCompletion`.
- `BudgetExceeded` y `OutOfMemory` nunca son capturables por JS.

### Opción B: *open upvalues* enlazados en pila (estilo Lua)

- Evita una asignación inicial si el closure nunca escapa, pero exige
  recorrer y cerrar punteros en cada `RET` y `unwind`, añadiendo complejidad
  y riesgo bajo `unsafe_code = "deny"`.

## Decisión

Se adopta la **Opción A**:

- `negu-vm` solo ejecuta `Arc<VerifiedModule>` (`AGENTS.md` §9), remapeando
  átomos locales al `AtomTable` de la instancia para compartir bytecode
  inmutable entre múltiples instancias (§19).
- `negu-builtins::bootstrap` instala en `global_obj` y sus prototipos las
  funciones nativas de capa 1 (`Object`, `Function.prototype.{call,apply}`,
  `Array`, `String`, `Number`, `Math`, `JSON`, `Error`/`TypeError`/
  `RangeError`/`SyntaxError`/`ReferenceError`).
- El host inyecta capacidades externas mediante `VmContext::register_native`
  (p. ej. `print` en `negu-cli` y `$262` en el corredor Test262); el núcleo
  no posee capacidades implícitas (§20).
- `negu-engine` expone `EngineBuilder`, `compile_to_nbc`, `load_nbc`,
  `run_module`, `eval` y `eval_in`, manteniendo `compiler` opcional.
- `negu-cli` incorpora `run <js|nbc>`, `build <js> --target bytecode [-o out]`
  e `inspect <nbc>`.

## Evidencia

La ejecución end-to-end (incluyendo `.nbc` sin `compiler`), closures,
recursión acotada, excepciones no capturables (`BudgetExceeded`/`OutOfMemory`)
y las 8 cargas de `benchmarks/workloads/` se verifican en
`crates/negu-engine/tests/phase3_conformance.rs` y en `ADR-0014`.

## Consecuencias

- El motor ejecuta programas ECMAScript completos sobre `.nbc` verificado.
- La misma instancia `Arc<VerifiedModule>` puede ejecutarse en múltiples
  `VmContext` aislados.
- `negu-vm` queda preparado para añadir T1 (inline caches y contadores de
  calor) en Fase 5 sin romper el contrato de `CallFrame` ni de `VerifiedModule`.
