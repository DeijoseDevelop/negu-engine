# ADR-0107: Conformidad Test262 — excepciones, clases, iteración asíncrona y builtins

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Contexto del plan:** Etapa 3B (`AC3` lote 2, `AC4` lote 3 y `AC7` promoción de passlists)

## 1. Contexto

Tras el lote 1 de `AC3` en Etapa 2 (`benchmarks/results/stage2-ac3-batch1/`), la corrida real de `tc39/test262` (`3bdf15a6e251`) mantenía `13 515` aprobadas en Nano (17 directorios base) y `28 251 / 37 148` en Core y Full (31 directorios ampliados). Los fallos se concentraban en ocho familias concretas del lenguaje y la biblioteca estándar:

1. Separadores numéricos inválidos aceptados sin error en el lexer (`0b_1n`, `1__2`, `1_.2`, `1._2`, `1e_2`, `1_n`).
2. Palabras reservadas aceptadas como identificadores de enlace o referencia (`var with`, `var x = with`, `yield`/`package`/`implements` en modo estricto).
3. Claves computadas en campos/objetos sin coerción `ToPrimitive(String)` en escritura (`slow_set_elem`) y evaluadas por instancia en lugar de al definir la clase (`[yield 9] = 1`).
4. `Function.length` calculado con el número total de parámetros en lugar del conteo previo al primer valor por defecto o parámetro `rest`.
5. Pérdida de la identidad exacta del objeto JS lanzado en `async`, `async function*`, `Promise`, `eval`, `GEN_NEXT` y `GEN_THROW`.
6. Prototipos primitivos (`String.prototype`, `Number.prototype`) sin `[[StringData]]`/`[[NumberData]]`, y ausencia de `Object.prototype.{__defineGetter__,__defineSetter__,__lookupGetter__,__lookupSetter__}` (Annex B).
7. Semántica de errores y orden de coerción en `DataView` (`RangeError` y `ToIndex`/`ToNumber`) y `Date.prototype.set*` (`valueOf` incluso con `NaN`, lectura previa y 0 argumentos -> `NaN`), además de `yield*`/`for await..of` con respaldo erróneo hacia `Symbol.iterator`.
8. Escapes de propiedades Unicode `RegExp \p{...}` y manejo de pares sustitutos UTF-16 en modo `u`/`v`.

Además, la primera verificación `--check-passlist` detectó regresiones previas o inducidas por los arreglos anteriores: `plain_dense` en `Array.prototype.sort` omitía *holes* sin comprobar la cadena de prototipos, `num_format_method` no rechazaba `Symbol`/`BigInt` tras corregir `Number.prototype`, `parse_function` heredaba `in_generator` para expresiones de función no generadoras en modo no estricto, y `Update`/asignaciones compuestas sobre `Index` invocaban `ToPropertyKey` dos veces o antes de `RequireObjectCoercible`.

## 2. Opciones consideradas

1. **Corregir únicamente las familias con mayor conteo en Core sin tocar `nano` ni las invariantes `.nbc`:** rápido, pero habría dejado regresiones en `conformance/nano_passlist.txt` y `Object.prototype` inconsistente frente a la especificación.
2. **Parches puntuales que rompieran el formato binario `.nbc` v1.2:** habría añadido un opcode o campo de función nuevo (`expected_len`), rompiendo compatibilidad con artefactos `.nbc` v1.0/v1.1/v1.2.
3. **Correcciones mínimas en lexer/parser/codegen/runtime/builtins sin cambiar el formato `.nbc` v1.2 y manteniendo `#![no_std]` + `alloc` en el núcleo:** conserva compatibilidad total, usa `DEF_METHOD` flag `7` para sobrescribir `length` configurable cuando `expected_len != arity`, conserva `last_thrown` en `Runner` y propaga entre *runners* mediante `ModernContextState::last_thrown` (ya en caja, sin alterar `VmContext` ni Nano), y usa tablas compactas de rangos `u32` en `negu-builtins/src/regexp.rs`.

## 3. Decisión

Se adopta la **opción 3**:

- **Lexer (`crates/negu-compiler/src/lexer.rs`):** validación estricta de `NumericLiteralSeparator` en `read_number` y `read_radix` (rechazo de `_` inicial, final y consecutivo).
- **Parser (`crates/negu-compiler/src/parser.rs`):** `bump_contextual_ident` valida `is_escaped_reserved_word` de forma incondicional (manteniendo intacto `parse_prop_name`), `parse_function` valida nombres/parámetros reservados cuando el cuerpo activa `'use strict'`, y las expresiones de función no generadoras ni asíncronas en modo no estricto parsean su nombre con `[~Yield, ~Await]` (ECMA-262 §15.2.5).
- **Codegen (`crates/negu-compiler/src/codegen.rs`):**
  - `FnBuilder::expected_len` + `emit_make_closure` sobrescriben `length` (`PropertyAttrs::CONFIGURABLE`, flag `7` de `DEF_METHOD`) en los 9 sitios de `MAKE_CLOSURE` solo cuando `expected_len != arity` (sin cambios al formato `.nbc`).
  - `emit_class` eleva las claves computadas de campos de instancia y estáticos no privados evaluándolas en orden fuente mediante `op::TO_PROP_KEY` y almacenándolas en celdas `Binding::Cell`.
  - `ExprKind::Update` y `ExprKind::Assign` compuesto/lógico sobre `Index` emiten `CHECK_OBJ_COERCIBLE` seguido de `TO_PROP_KEY` una sola vez (la asignación simple `=` permanece intacta).
  - `yield*` en `async function*` y `for await..of` comprueban nulidad (`== null`) sobre `[Symbol.asyncIterator]` sin tocar `Symbol.iterator` ante excepción o valor no invocable; en `async function*`, `yield*` espera los resultados de `next(sent)` y retorna el `value` final cuando `done` es verdadero.
- **Preservación de excepciones (`crates/negu-vm/src/{context,frame,lib,stdlib1,stdlib2,async_mod,debug,deopt,aot}.rs`):** `last_thrown: Option<Value>` permanece en `Runner` (preservando exactamente los desplazamientos de campo de `Runner` y `VmContext` de `stage3a-final`, con `0 B` añadidos a `VmContext` y `0 B` a Nano). La propagación entre *runners* (`run_loaded`/`call_with_runner` hacia `handle_callback_err`, `eval`, `vm_err_to_reason`, `resolve_value`, `run_thenable_job` y `promise_combinator` vía `take_last_thrown`, además de la copia explícita desde `drive_async`/`drive_async_gen`) utiliza `ModernContextState::last_thrown` (ya en caja), trazado en `frame.rs::trace_modern`. `debug`/`deopt` guardan y restauran `runner.last_thrown` directamente.
- **Objetos, `Array.sort` y builtins (`crates/negu-builtins/src/lib.rs`, `crates/negu-vm/src/{lib,sequence,stdlib1,stdlib2}.rs`):**
  - `slow_set_elem` coerciona claves objeto con `PrimitiveHint::String` en `!NANO`.
  - `plain_dense` en `sequence.rs` exige `v.iter().all(|x| !x.is_hole())` para no omitir elementos heredados del prototipo.
  - `string_proto` y `number_proto` se crean como `PrimitiveWrapper` (`""` y `0`); `num_format_method` coerciona `arg0` y rechaza `Symbol`/`BigInt` con `TypeError`.
  - `Object.prototype.{__defineGetter__,__defineSetter__,__lookupGetter__,__lookupSetter__}` (`NativeFnId(581..=584)`).
  - `DataView` y `Date.prototype.set*` usan `coerce_index`/`coerce_number_opt` (`RangeError` en índices fuera de rango, orden `ToNumber` antes de comprobar límites, evaluación de argumentos incluso con fecha `NaN`, lectura previa y 0 argumentos -> `NaN`).
- **RegExp (`crates/negu-builtins/src/regexp.rs`):** soporte `#![no_std]` compacto para 12 scripts (`Script`/`sc`/`Script_Extensions`/`scx`), alias completos de `General_Category` y 19 propiedades binarias; decodificación de pares sustitutos UTF-16 a `u32` en modo `u`/`v`, `ClassItem::SingleCp(u32)` y omisión de inicios en medio de un par sustituto en `CompiledRegex::find`.

## 4. Evidencia

Barrido completo de `tc39/test262` (`3bdf15a6e251`) bajo `scripts/limit-load.sh` (`benchmarks/results/stage3b-test262/`):

| Perfil / suite | Base `ADR-0091` / `ADR-0077` | Etapa 2 (`stage2-ac3-batch1`) | Etapa 3B (`stage3b-test262`) | Ganancia vs. base | Pérdidas | Crashes |
|---|---:|---:|---:|---:|---:|---:|
| Nano (17 dirs base) | 13 358 / 16 224 (82,34 %) | 13 515 | **13 706 / 16 225 (84,47 %)** | +348 | 0 | 0 |
| Core (31 dirs ampliados) | 27 952 / 37 148 (75,25 %) | 28 251 | **29 506 / 37 148 (79,43 %)** | +1 554 | 0 | 0 |
| Full (31 dirs ampliados) | 27 952 / 37 148 (75,25 %) | 28 251 | **29 506 / 37 148 (79,43 %)** | +1 554 | 0 | 0 |
| `I6` `built-ins/AggregateError` (Core/Full) | 21 / 4 / 0 / 0 | — | **21 / 4 / 0 / 0** | 0 | 0 | 0 |
| `I6` `language/module-code` (Core/Full) | 114 / 220 / 267 / 0 | — | **116 / 218 / 267 / 0** | +2 | 0 | 0 |

Nota sobre denominadores: `nano.json` reportó `13 706` aprobadas, `2 519` fallidas, `15 037` omitidas (`31 262` archivos totales, `16 225` ejecutadas). En `nano-failures.json`, una fracción mayoritaria de los `2 519` fallos corresponde a capacidades deliberadamente ausentes del perfil Nano (`eval is not defined`: 276, `compilador deshabilitado`: 167, `Date is not defined`: 145, `RegExp is not defined`: 118, `Uint8Array is not defined`: 83), además de sintaxis/semántica aún pendiente (`Ident("with")` / negativos: 345). En Core/Full (`7 642` fallidas), los mayores grupos restantes son expectativas de `TypeError`/`Test262Error` sin lanzar (`678`/`577`), negativos de parseo (`674`), propiedades Unicode de `RegExp` aún no cubiertas (`390`) y referencias a `$262` de realms (`327`).

Ambas passlists (`conformance/nano_passlist.txt` y `conformance/regression_passlist.txt`) fueron promovidas y verificadas con `--check-passlist` reportando `0` regresiones (`13 706/13 706` y `29 506/29 506`).

Pruebas focalizadas añadidas en `crates/negu-engine/tests/semantics_regression.rs`:
- `ac3_batch2_exceptions_reserved_computed_fields_length_and_annex_b`
- `ac3_batch2_computed_field_key_hoisting`
- `ac3_batch2_passlist_regression_fixes`
- `ac4_batch3_dataview_date_async_yield_star_and_regexp_props`

Verificación de trazado y disposición de memoria tras mantener `last_thrown` en `Runner` y mover únicamente el respaldo entre *runners* a `ModernContextState`: la comparación `objdump` normalizada frente a `stage3a-final` muestra `0` diferencias reales de instrucciones en `dispatch_until` (`3 314` en Nano y `4 224` en Core) y en el resto de funciones calientes de Nano y Core (salvo `slow_set_elem` en Core por la coerción `!NANO`), y `0` diferencias en los `.nbc` de las `10` cargas base. La variación residual observada en `r2` (`1,033–1,081×` en `fibonacci`/`closures`/`deltablue`/`arithmetic-loop`/`string-build`/`richards`) coincide con el desplazamiento de alineación de `dispatch_until` en Zen 3 (`align64`: `0→16` en Nano y `0→48` en Core).

## 5. Consecuencias

- **Mejora:** `+1 554` pruebas en Core/Full (`79,43 %`) y `+348` en Nano (`84,47 %`) sin pérdidas ni cierres inesperados, y preservación fiel de objetos de excepción en flujos asíncronos, promesas, generadores y `eval`.
- **Restricción asumida:** la cobertura completa de propiedades Unicode de `RegExp` (613 archivos generados en Test262) queda fuera de esta etapa para evitar inflar el binario `#![no_std]` con tablas completas de CLDR/UCD; los `390` fallos restantes por propiedades no listadas se documentan explícitamente.
- **Compatibilidad:** `.nbc` v1.0/v1.1/v1.2 y la ABI C no cambian.
