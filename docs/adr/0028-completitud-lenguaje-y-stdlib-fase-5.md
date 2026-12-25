# ADR-0028: Completitud de lenguaje y biblioteca estándar de Fase 5

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5 (cierre de deudas de lenguaje y stdlib moderna)
- **Especificación v4.0:** secciones 7, 13, 14, 15, 19 y 20

## Contexto

Al cerrar la Fase 5 inicial (`ADR-0025`) quedaron seis áreas explícitamente
pendientes en el lenguaje y la biblioteca estándar (`AGENTS.md` §2 y
`conformance/test262.toml`):

1. `eval` y `new Function`.
2. Clases modernas: campos públicos/privados de instancia y estáticos, métodos
   y accesores `#privados`, y bloques `static { ... }`.
3. `WeakRef` y `FinalizationRegistry`.
4. `SharedArrayBuffer` y `Atomics`.
5. Iteración asíncrona (`async function*`, `for await..of`,
   `Symbol.asyncIterator`).
6. Extensiones de `RegExp`: grupos nombrados (`(?<name>...)`, `\k<name>`,
   `.groups`), *lookbehind* (`(?<=...)`, `(?<!...)`), escapes de propiedades
   Unicode (`\p{...}`, `\P{...}`), bandera `d` (`.indices`) y bandera `v`
   (`unicodeSets`).

Además, durante las pruebas de clases privadas se detectaron tres defectos
reales en el núcleo:

- `FunctionTarget::Native` en `Runner::push_call` (y los getters/setters de
  `read_prop_cached`/`read_prop_value`/`write_prop_cached`) devolvía
  `Err(VmError::UncaughtException)` / `Err(VmError::TypeError)` sin desenrollar
  hacia el `try/catch` JS llamador cuando `Function.prototype.call`/`.apply` o
  un descriptor lanzaba una excepción.
- `StmtKind::ClassDecl` liberaba `ctor_reg` después de `declare_var`, causando
  que una segunda clase en el mismo ámbito sobrescribiera el registro de la
  primera; además `hir.rs::visit_class` visitaba métodos en orden fuente
  mientras `emit_class` compilaba `constructor` primero.
- `op::DEF_METHOD` definía accesores privados sin `CONFIGURABLE`, impidiendo
  combinar el par `get #x` / `set #x` en `Heap::define_property`.

## Opciones consideradas

### Opción A: implementación aditiva `#![no_std]` sin romper `.nbc` ni `ObjectKind <= 24 B`

- **`eval`/`new Function`:** `EvalCompiler` (`Rc<dyn Fn(&str) -> Result<Arc<VerifiedModule>, String>>`)
  inyectado en `VmContext` por `Engine::create_context()` solo bajo
  `#[cfg(feature = "compiler")]`. Preserva el grafo unidireccional
  (`negu-vm` no depende de `negu-compiler`). Sin `compiler`, lanza `TypeError`
  capturable (`"compilador deshabilitado"`).
- **Clases modernas:** `TokenKind::PrivateIdent(String)` y *name mangling*
  único por clase `"\0#c{id}:{name}"` más átomo de marca `"\0#c{id}:__brand"`.
  `AtomTable::is_private_atom` oculta estos átomos en `Object.keys`,
  `Object.values`, `Object.entries`, `Object.getOwnPropertyNames`,
  `Object.getOwnPropertySymbols`, `Reflect.ownKeys`, `for..in` y
  `JSON.stringify`. En la VM se salta la IC de T1 para átomos privados y se
  exige propiedad propia o marca de clase (si no, `TypeError` capturable).
  `op::DEF_METHOD` incorpora `flags = 3` (dato/método privado no enumerable),
  `flags = 4` (getter privado) y `flags = 5` (setter privado), manteniendo
  intacto el formato `.nbc` v1.2.
- **`WeakRef`/`FinalizationRegistry`:** variantes `ObjectKind::WeakRef(Option<ObjectHandle>)`
  y `ObjectKind::FinalizationRegistry(Box<FinalizationRegistryData>)` más
  `pending_finalizers: Vec<(Value, Value)>` en `Heap`. Tras el punto fijo de
  *ephemerons*, el *sweep* limpia referencias muertas y mueve finalizadores
  pendientes a la cola `VmContext.jobs`, ejecutándose únicamente cuando el host
  invoca `poll_jobs` (`AGENTS.md` §3.8).
- **`SharedArrayBuffer`/`Atomics`:** `ObjectKind::SharedArrayBuffer(Arc<Vec<AtomicU8>>)`
  (`#![no_std]`, cero `unsafe`, compatible con `wasm32-unknown-unknown`).
  `TypedArray` y `DataView` leen/escriben sobre ambos tipos de búfer usando
  `Ordering::SeqCst` para `SharedArrayBuffer`. `Atomics` implementa `load`,
  `store`, `add`, `sub`, `and`, `or`, `xor`, `exchange`, `compareExchange`,
  `isLockFree`, `wait` no bloqueante (`"not-equal"` / `"timed-out"`) y
  `notify` (`0`).
- **Iteración asíncrona:** `Symbol.asyncIterator` (`sym::ASYNC_ITERATOR = 4`),
  campos `is_async_gen`/`last_suspend_was_await` en `Box<GeneratorData>`,
  `drive_async_gen` devolviendo `Promise` en `.next()`/`.return()`/`.throw()`, y
  *lowering* de `for await..of` en `codegen.rs` reutilizando `op::AWAIT` y
  respaldo en `FOR_OF_INIT`/`FOR_OF_NEXT` (sin opcodes nuevos).
- **`RegExp` extendido:** banderas `d` (`hasIndices`) y `v` (`unicodeSets`,
  mutuamente excluyente con `u`), grupos nombrados `(?<name>...)` +
  `\k<name>` + `match.groups`, *lookbehind* `(?<=...)`/`(?<!...)` acotado por
  presupuesto, escapes `\p{...}`/`\P{...}` (`ASCII`, `Letter`/`L`, `Ll`, `Lu`,
  `Nd`, `N`, `White_Space`, `Hex_Digit`, `P`, `Script=Latin`), `.indices` /
  `.indices.groups` y clases anidadas bajo `v`.
- **Propagación de excepciones desde callbacks nativos:** `Runner::last_thrown`
  y helper `Runner::handle_callback_err` propagan `UncaughtException` y
  `TypeError` hacia `try/catch` JS llamadores sin volver capturables los
  errores del motor (`BudgetExceeded`, `StackOverflow`, `Interrupted`,
  `OutOfMemory`, `InvalidBytecode`).

### Opción B: añadir nuevos opcodes `.nbc` y acoplar `negu-compiler` a `negu-vm`

- Descartada porque rompería la compatibilidad de `.nbc` v1.2 y violaría el
  invariante de dependencias unidireccionales (`AGENTS.md` §3.1 y §3.4).

### Opción C: dejar estas características fuera de Fase 5

- Descartada por requerimiento de cierre completo de las Fases 1 a 5.

## Decisión

Se adopta la **Opción A**, preservando `size_of::<ObjectKind>() <= 24`
(`16 B`), el núcleo `#![no_std] + alloc`, `unsafe_code = "deny"` fuera de
`negu-ffi/src/abi.rs`, cero dependencias externas y el formato `.nbc` v1.2.
Se corrigen en la misma unidad los tres defectos detectados (`handle_callback_err`,
`StmtKind::ClassDecl`/`visit_class` y `CONFIGURABLE` en accesores privados).

## Evidencia

- Suite `crates/negu-engine/tests/phase5_debts_lang.rs`: 6/6 pruebas pasan en
  T0 y T1 (incluyendo supervivencia al GC de `WeakRef`/`FinalizationRegistry` y
  generadores asíncronos, comprobación de que los finalizadores esperan a
  `poll_jobs` y verificación cruzada de marca en clases privadas).
- Prueba unitaria `eval_without_compiler_feature_throws_type_error` bajo
  `cargo test -p negu-engine --no-default-features`: pasa.
- Invariantes verificados: `size_of::<ObjectKind>() = 16 B`,
  `size_of::<HeapObject>() = 80 B`, `phase4_host` 5/5 en debug,
  `--features intl`, `--no-default-features`, y `wasm32-unknown-unknown` con y
  sin `intl`.
- Limitación conocida y transparente: `Atomics.wait` es no bloqueante en el
  núcleo monohilo (`#![no_std]`), y `\p{...}` cubre un conjunto acotado de
  propiedades Unicode integradas sin tablas CLDR/UCD completas; las corridas
  reales de Test262 tras retirar estas etiquetas de `unsupported_features` se
  publicarán en `ADR-0029` y `ADR-0031`.

## Consecuencias

- `eval`, `new Function`, clases con miembros `#privados` y `static {}`,
  `WeakRef`/`FinalizationRegistry`, `SharedArrayBuffer`/`Atomics`,
  `async function*`/`for await..of` y las extensiones modernas de `RegExp`
  quedan disponibles de forma nativa sin dependencias externas ni cambios en
  `.nbc`.
- Las excepciones JS lanzadas a través de `.call()`/`.apply()`, getters y
  setters ahora son capturables de manera uniforme por `try/catch`.
- Los compilados sin `compiler` siguen funcionando y rechazan `eval` con
  `TypeError` capturable.
- El siguiente paso (`ADR-0029`) corrige la conformidad Test262 base y habilita
  `flags: [module]` en `negu-test262`.
