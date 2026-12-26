# ADR-0044: Correcciones de semántica de closures, `for (let)`, arrow `this`, etiquetas, `arguments`, TDZ y `delete`

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Autoría:** equipo de Negu Engine

## Contexto

Una evaluación externa independiente (y nuestra auditoría adicional del frontend
y runtime) identificó múltiples defectos silenciosos en JavaScript básico que
producen resultados incorrectos sin emitir errores:

1. **Desajuste `hir.rs` ↔ `codegen.rs`:** `hir.rs` registraba `fn_captured` en
   postorden mientras `codegen.rs` consumía `next_fn_cursor` en preorden (con
   `FunctionDecl` hoisted desplazando el orden), asignando conjuntos de captura
   erróneos a closures anidadas.
2. **Entorno compartido en `for (let ...)`:** todas las iteraciones mutaban la
   misma celda `UpvalueCell`, haciendo que `fns.push(() => i)` produjera `3,3,3`
   en lugar de `0,1,2`, y `for (let [a, b] = ...)` ignoraba destructuring.
3. **`this` léxico en arrow functions:** el compilador emitía
   `fn_flags::ARROW`, pero la VM nunca respetaba la bandera ni permitía
   capturar `this` léxico ni bloqueaba `new arrowFn()`.
4. **Etiquetas `break`/`continue`:** `codegen.rs` asignaba la etiqueta *después*
   de compilar el cuerpo del bucle, dejando `break etiqueta` y
   `continue etiqueta` sin parchear (`JMP 0`, bucle infinito).
5. **`arguments` y `...rest`:** `fn_flags::USES_ARGS` no se conectaba desde
   `hir.rs`, `op::LD_ARGS` carecía de manejador en la VM y `...rest` emitía un
   array vacío.
6. **TDZ en bloques y `let` sin inicializador:** los bloques no predeclaraban
   `let`/`const`/`class`, permitiendo leer variables externas antes de la
   sombra local, y `LOAD_UPVAL`/`STORE_UPVAL` no comprobaban
   `Value::UNINITIALIZED`.
7. **Expresiones de función nombradas:** `function named() { ... }` no ligaba
   `named` dentro de su propio ámbito léxico.
8. **`delete`, `Object.create(null)`, `Function.prototype.apply` y
   `String(undefined)`:** `Heap::delete_property` limpiaba el slot sin
   retirar la propiedad de la `Shape` (manteniendo `in` y `Object.keys`
   activos), `object::create` sustituía `null` por `object_proto`,
   `FN_APPLY` ignoraba `arguments` y array-likes, y `ctor_string` devolvía
   `""` para `String(undefined)`.

Además, al revisar el cambio en `delete_property` se detectó un riesgo de
colisión de slots si se insertaba una nueva propiedad tras eliminar otra
(`base.properties.len()` reutilizaba el slot de una propiedad viva).

## Opciones consideradas

1. **Parches puntuales en `codegen.rs` manteniendo `next_fn_cursor`:**
   - Ventaja: diff mínimo.
   - Coste: mantiene frágil el acoplamiento posicional ante hoisting, clases y
     bloques estáticos.
2. **Indexar análisis por `(span.start, span.end)` y corregir invariantes de
   runtime (`Shape` diccionario, `LD_ARGS`, `LOAD_UPVAL`/`STORE_UPVAL` TDZ,
   `delete_property`, `object::create`, `FN_APPLY`):**
   - Ventaja: elimina de raíz la clase entera de desajustes posicionales,
     preserva `Compact64`, `ObjectKind` (16 B) y `#![no_std]` sin dependencias
     externas ni cambios al formato `.nbc`.
   - Coste: refactorización acotada de `hir.rs` y `codegen.rs` más una suite de
     regresión dedicada (`semantics_regression.rs`).

## Decisión

Se adopta la **opción 2**:

- `hir::ScopeAnalysis` pasa de vector posicional a `root: FnAnalysis` más
  `by_span: BTreeMap<(u32, u32), FnAnalysis>`, registrando `captured`,
  `uses_args` y `captures_this` (propagado a través de cadenas de arrow
  functions y bloques `static {}`).
- `codegen.rs` enlaza `"\0this"` como `UpvalueCell` cuando una función no-arrow
  (o el script raíz / bloque `static {}`) tiene `captures_this`, guarda y
  limpia `static_this_reg` al entrar en funciones anidadas y hace que
  `ExprKind::This` dentro de arrow functions cargue `"\0this"`.
- `negu-vm` rechaza `new arrowFn()` con `TypeError` en `push_call` y
  `push_call_from_regs`.
- `for (let ...)` y `for (const ...)` crean un entorno por iteración clonando
  las celdas capturadas (`LOAD_CELL` + `MAKE_CELL`) antes del primer `cond` y
  en `cont_pc` (alcanzado por *fallthrough* y `continue`, antes de `update`), y
  soportan patrones destructuring y `let x;` sin inicializador.
- Las etiquetas se propagan mediante `pending_labels` y `is_loop_or_switch`
  antes de compilar el cuerpo del bucle/switch/bloque; un `break`/`continue`
  sin destino válido ahora devuelve `CompileError::syntax` en lugar de emitir
  `JMP 0`.
- `op::LD_ARGS` se implementa en la VM, `fn_flags::USES_ARGS` se activa cuando
  `has_rest || uses_args`, `...rest` copia `[arity..length]` y `"arguments"` se
  enlaza (o promueve a celda si es capturado por arrows).
- `predeclare_block_lexicals` declara `let`/`const`/`class` en `emit_script_or_fn_body`,
  `Block`, `Try` (`block`/`catch`/`finally`) y `Switch`; `let x;` sin
  inicializador se inicializa explícitamente a `undefined`; `emit_store_binding`,
  `op::LOAD_UPVAL` y `op::STORE_UPVAL` comprueban TDZ (`ReferenceError`).
- Las expresiones de función nombradas enlazan su nombre como `Cell` constante
  en un ámbito temporal alrededor de su cuerpo.
- `Heap::delete_property` marca la nueva forma como `is_dictionary = true`,
  limpia `transitions` y elimina el descriptor; `ShapeTable::transition_add`
  busca el primer slot libre cuando `base.is_dictionary` es verdadero para
  evitar colisiones de slots.
- `object::create` / `native::OBJECT_CREATE` respetan `null` y lanzan
  `TypeError` para no-objetos; `native::FN_APPLY` acepta arrays, `arguments` y
  array-likes; `ctor_string` distingue 0 argumentos (`""`) de
  `String(undefined)` (`"undefined"`).

Quedan descartados cambios al formato `.nbc`, nuevas dependencias y cambios en
el perfil Nano fuera de las correcciones compartidas del runtime/GC.

## Evidencia

La suite `crates/negu-engine/tests/semantics_regression.rs` verifica todos los
casos anteriores (closures en `for (let)` con mutación en cuerpo/`continue`/
closure en `init`/destructuring/`for..of`/`for..in`, `counter`/`sibs`/
`grandparent`/`hoistOrder`/clases, arrow `this` + `static {}` + `new arrow()`,
etiquetas apiladas y bloque etiquetado, `arguments` + arrows + `...rest` +
`apply`, TDZ de bloque y `let` sin inicializador, expresiones nombradas,
`delete` sin colisión de slots y `Object.create(null)`). La verificación
completa de workspace, perfiles (`nano`, `full`, `fixed-handles`), `wasm32` y
`backends/negu-aot` se ejecuta antes del commit; la medición de impacto global
en Test262 y `negu-lab` se consolida en `ADR-0047`.

## Consecuencias

- **Más fácil:** razonar sobre closures, `this`, `arguments`, TDZ y etiquetas;
  añadir pruebas diferenciales contra QuickJS-ng sin falsos positivos básicos.
- **Más difícil:** `delete` pasa objetos a forma diccionario y clona su
  `Shape`, y `for (let)` con captura asigna una celda extra por iteración
  (coste esperado acorde a la semántica ECMA-262).
- **Límites conocidos:** `super`, `Number.prototype.toString(radix)`,
  `String.prototype.replace`/`split`, `JSON.stringify`, `class extends Error`,
  `error.stack`, `?.`, `[a,b]=[b,a]`, tagged templates, `Date` y `poll_jobs` en
  CLI se abordan en `ADR-0045` y `ADR-0046`.
