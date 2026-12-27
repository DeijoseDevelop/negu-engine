# ADR-0063: corregir profundidad del compilador, rest en arrows, `of`/`static` y `__proto__`

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Auditoría prioritaria (AU3-A, previa a Fase 7)
- **Especificación v4.0:** §§7, 9, 10, 20

## Contexto

La auditoría inicial (`benchmarks/results/a1-baseline-9cbfc31/audit-repro-before.json`) reprodujo cinco defectos del frontend y compilador agrupados en el lote AU3-A:

1. **AU3.13 (desestructuración profunda):** `parse_pattern` no llamaba a `enter`/`leave`, y seis recorridos de `Pattern` en `parser.rs` junto con `collect_pattern_names` en `hir.rs` eran recursivos. `var [[[...]]]=1` abortaba el proceso con `SIGABRT` (estado 134) desde profundidad `300`.
2. **AU3.1 (parámetros rest y coma final en arrow functions):** `(...args) =>` y `async (...args) =>` fallaban en el parser con `token inesperado en expresión: Ellipsis`.
3. **AU3.6 (`of` y `static` contextuales):** `TokenKind::Of` y `TokenKind::Static` se rechazaban como identificadores, parámetros, declaraciones y etiquetas incluso donde ECMA-262 los permite (manteniendo restricciones en modo estricto, clases y `for..of`).
4. **AU3.12 (anidamiento de funciones y cadenas `.then()`):** las cadenas literales de `254` o más llamadas `.then()` chocaban con `MAX_CODEGEN_DEPTH = 256` porque `AccessStep` en `codegen.rs` no aplanaba `ExprKind::Call`. Además, las funciones anidadas chocaban con el coste acumulado de `enter()` en `parse_assign_expr`.
5. **AU3.9 (`__proto__` en literales de objeto):** `ObjectProp` no distinguía `{ __proto__ }` (shorthand) de `{ __proto__: p }`, no se emitía `op::SET_PROTO` en literales de objeto, no se rechazaba `__proto__:` duplicado y `op::SET_PROTO` no ignoraba primitivos.

Al medir los marcos de pila reales con `objdump` durante la implementación se observó además que:

- En compilación de depuración (sin optimizar), `parse_stmt_inner` ocupa `20 168 B`, `parse_primary_inner` `14 264 B`, `parse_lhs_expr` `12 184 B` y `parse_paren_arrow_or_expr` `6 136 B` (tras extraer `parse_array_literal` y `parse_object_literal`), haciendo que un reseteo de `self.depth` por función abriera desbordamientos en pila de `1 MiB` (tanto en `55` expresiones de función en debug como en `128` en release).
- En compilación optimizada (`release`), `parse_for_tail` ocupa `1 488 B`, `parse_primary_inner` `1 480 B`, `parse_stmt` `984 B`, `parse_paren_arrow_or_expr` `888 B` y `parse_function` `856 B` (`hir::visit_expr` y `ast::drop_ast_iteratively` ya son iterativos).

## Opciones consideradas

### Opción A: resetear `self.depth = 0` por función con `fn_depth` independiente

- Descartada: permite combinaciones (`if` + `function` anidados) que superan `1 MiB` en pila nativa tanto en debug como en release (reproducido durante el desarrollo).

### Opción B: contador unificado `self.depth` con coste por regla + recorridos iterativos

- Extraer `parse_array_literal` y `parse_object_literal` de `parse_primary_inner` para reducir su marco de pila.
- Quitar el `enter()` redundante a la entrada de `parse_assign_expr` (conservándolo solo en la recursión del lado derecho de asignación) y usar un único contador `self.depth` con `enter_cost`/`leave_cost`:
  - `debug`: `MAX_PARSE_DEPTH = 32`, `PRIMARY_DEPTH_COST = 2` (corta `[`/`(` en 16 niveles y `if` en 32, con margen seguro bajo `1 MiB`).
  - `release`: `MAX_PARSE_DEPTH = 192`, `PRIMARY_DEPTH_COST = 1` (admite `55+` expresiones de función anidadas, `95` arrows y `191` declaraciones de función, manteniendo `< 1 MiB`).
- Envoltorio `enter`/`leave` en `parse_pattern`, conversión a iterativo de los seis helpers de `Pattern` en `parser.rs` y `hir::collect_pattern_names`, y guardia `pattern_depth <= 256` en `emit_pattern_bind` y `emit_destructure_assign`.
- `ChainStep` iterativo en `codegen.rs` cubriendo `Member`, `PrivateMember`, `Index` y `Call` (eliminando el límite en cadenas `.then()`).
- `parse_paren_arrow_or_expr` para rest y coma final en `(...) =>` y `async (...) =>` (incrementando temporalmente `self.in_async` al parsear parámetros de `async (...) =>` para rechazar `await` incluso en rest de arrows anidados en valores por defecto).
- Helpers `is_contextual_ident`/`bump_contextual_ident` para `of` (sloppy y strict) y `static` (solo sloppy y fuera de clases), excluyendo `TokenKind::Of` en la rama de parámetro único `async x =>` para preservar `for await (async of [...])`, y `parse_fn_body_block` para activar `self.is_strict` al leer `"use strict"` en el prólogo y rechazar `{ static }` shorthand en modo estricto.
- Añadir `ObjectProp::is_shorthand`, emitir `op::SET_PROTO` y rechazar `__proto__:` duplicado únicamente al emitir literales de objeto (no en asignación por desestructuración `({ __proto__: a, __proto__: b } = o)`), y hacer `op::SET_PROTO` no-op en `negu-vm` cuando el valor no sea objeto ni `null`.

## Decisión

Se adopta la **Opción B**.

## Evidencia

- **Antes (`audit_au3` previo):** `0/5` aprobadas (`au3_13` abortó con `SIGABRT 134` en `arr, depth=300`).
- **Después (`audit_au3` + `embedder_safety` en pila de `1 MiB`):**
  - Debug: `audit_au3` `5/5` (`5` funciones anidadas, `600` `.then()` literales, `1 000` `.then()` en bucle, rechazo `SyntaxError` para `path_fn(2000)` y `18/18` subprocesos de desestructuración `50..20000` con límite de `16 MiB` y timeout `10 s`) y `embedder_safety` `4/4`.
  - Release: `audit_au3` `5/5` (`55` funciones anidadas expr/decl/arrow, `600` `.then()` literales, `1 000` `.then()` en bucle, `SyntaxError` para `path_fn(2000)` y `18/18` subprocesos `50..20000`) y `embedder_safety` `4/4`.
- **Regresiones Test262 atrapadas y corregidas antes de cerrar:** la primera pasada del ratchet devolvió `23045/23048` (`await-as-param-rest-nested-arrow-parameter-position.js`, `identifier-shorthand-static-invalid-strict-mode.js` y `head-lhs-async.js`). Tras los tres ajustes indicados en la Opción B, el ratchet volvió a `23048/23048` aprobadas (`0` regresiones).
- **Diferencial de 3 vías (`tests/differential/corpus.js`, sección 29 `au3a_core` + `au3a_then`, `71` líneas):** `0 B` de diferencia entre `quickjs-ng v0.19.0`, `negu run --tier t0`, `negu run --tier t1` y `negu build --target native` (tras recompilar `backends/negu-aot` en release).
- **Verificaciones:** las 5 puertas de `AGENTS.md §6` en verde, `nano` aislado + `check-nano-symbols.sh` sin símbolos fugados, suite AOT (LLVM y Cranelift) en verde (`differential_aot` `2/2`, `negu-aot-mir` `2/2`).

## Consecuencias

- La desestructuración profundamente anidada deja de abortar el proceso en debug y release.
- Las cadenas largas de llamadas (incluyendo `600` `.then()` literales) dejan de tener límite accidental en codegen.
- Se mantiene una diferencia explícita y segura entre debug y release para el límite de anidamiento sintáctico de funciones sobre pila de `1 MiB`.
- Sin cambios en ABI C, formato `.nbc` ni tamaño de `ObjectKind`.
