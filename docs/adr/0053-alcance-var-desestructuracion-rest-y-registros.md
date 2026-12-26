# ADR-0053: Alcance de `var` en bloques, preservación de registros y desestructuración rest de objetos

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5+ (conformidad semántica)
- **Especificación v4.0:** secciones 7, 10, 12 y 16

## Contexto

Tras `ADR-0051` y `ADR-0052`, una tercera revisión externa detectó tres fallos
semánticos graves y la causa del `NaN` remanente al ejecutar el arnés completo
de Octane (`base.js`):

1. **Pérdida de `var` declarada en bloques dentro de funciones:**
   `Compiler::declare_var` consultaba únicamente `scopes.last()`, de modo que
   cualquier `var` dentro de `if`, `for` (con o sin `&&`/`||`), `for..in`,
   `for..of`, `try`/`catch`/`finally`, `switch` o `{}` creaba un registro nuevo
   en el ámbito de bloque, ocultaba el binding elevado en `scopes[0]` y se
   perdía al ejecutar `pop_scope()`. En `base.js` de Octane, `Measure(data)`
   hacía `for (var i = 0; ...; i++) {}` y luego `data.runs += i`, sumando
   `undefined` y produciendo `RESULT Richards: NaN` / `SCORE: NaN`.
   Además, `catch (e) { var e = 2; }` no aplicaba ECMA-262 Annex B.3.5 ni en
   script raíz ni dentro de funciones, y los bloques `static {}` de clases no
   elevaban sus `var` al ámbito propio del bloque estático (ECMA-262 §15.7.14).
2. **Clobbering silencioso de registros en desestructuración y parámetros `...rest`:**
   `codegen.rs` invocaba `free_to(mark)` después de `emit_pattern_bind`,
   reutilizando registros permanentes asignados por `declare_var` por encima de
   `mark` en parámetros `...rest`, `catch ({a, ...r})`, `for (let {a, ...r} of ...)`
   y parámetros desestructurados `function f({a, ...r}, z)`.
3. **Desestructuración rest de objetos, `OBJ_SPREAD`, `Object.assign` y claves computadas:**
   - `PatternKind::Object` no excluía ninguna propiedad antes de `OBJ_SPREAD`.
   - `ExprKind::Object` omitía claves `Number` y `Computed` y borraba tras
     copiar (disparando getters/trampas `Proxy` en claves excluidas).
   - `op::OBJ_SPREAD` y `Object.assign` delegaban en `negu_builtins::object::assign`,
     copiando slots crudos (getters aparecían como `{}`), ignorando `Proxy`,
     strings, arrays y `TypedArray`, y sin lanzar `TypeError` en `null`/`undefined`.
   - `slow_get_elem` devolvía `undefined` para claves objeto
     (`{ toString() { return 'a'; } }`) y para `null[0]`/`undefined[0]`, y
     `read_prop_value` no resolvía índices canónicos `"0"` en strings/arrays.

## Opciones consideradas

### Opción A: corregir `declare_var`/`hir`, predeclarar patrones y añadir 3 opcodes mínimos retrocompatibles

- Añadir `var_scope_base` en `FnBuilder` y `static_var_base` en `hir::FnFrame`,
  reutilizando el binding existente en `scopes[base..].rev()` para `VarKind::Var`
  (y `scopes[1..].rev()` en script raíz para Annex B.3.5).
- Añadir `Compiler::predeclare_pattern` antes de reservar temporales en los 5
  puntos de entrada de `emit_pattern_bind`, y un helper común
  `emit_obj_prop_get_into`.
- Añadir tres opcodes retrocompatibles en `negu-bytecode` sin cambiar
  `NBC_MINOR` ni `requires_modern`: `COPY_DATA_PROPS` (`0x6D`, `REG_REG`),
  `CHECK_OBJ_COERCIBLE` (`0x6E`, `NONE`) y `TO_PROP_KEY` (`0x6F`, `NONE`).
- Implementar `copy_data_properties` (con `RootScope`, `self.temp` y guardas
  `!NANO`) compartido por `OBJ_SPREAD`, `COPY_DATA_PROPS` y `Object.assign`.
- Compromiso: añade 3 opcodes y un helper de runtime en `negu-vm`, pero evita
  duplicar semántica ECMA-262 en codegen, mantiene Nano aislado y preserva
  compatibilidad total con `.nbc` v1.0/v1.1/v1.2 y con `negu-aot` vía
  `exec_cold_at_pc`.

### Opción B: emitir borrados `DEL_PROP` tras `OBJ_SPREAD` solo en `codegen`

- No requeriría opcodes nuevos, pero seguiría evaluando getters y trampas
  `Proxy` en propiedades excluidas, evaluaría claves computadas dos veces y no
  arreglaría `Object.assign` ni `null`/`undefined`.

### Opción C: mantener `slow_get_elem` devolviendo `undefined` en `null`/`undefined`

- Preservaría 14 pruebas previas de Test262 que pasaban por accidente, pero
  violaría ECMA-262 en acceso a propiedades (`null[0]`, `undefined[x]`).

## Decisión

Se adopta la **Opción A** (descartando B y C):

1. **`crates/negu-bytecode/src/opcodes.rs`:** se añaden `COPY_DATA_PROPS`
   (`0x6D`), `CHECK_OBJ_COERCIBLE` (`0x6E`) y `TO_PROP_KEY` (`0x6F`).
2. **`crates/negu-compiler/src/{hir.rs, codegen.rs}`:**
   - `FnFrame::static_var_base` en `hir.rs` mantiene `var` y `function` dentro
     de `static {}` sin fugarse a `locals` externos.
   - `FnBuilder::var_scope_base` y `declare_var` resuelven `VarKind::Var` en
     `scopes[base..].rev()` (funciones/`static {}`) y en `scopes[1..].rev()`
     (scripts raíz, Annex B.3.5); `static {}` reutiliza `emit_script_or_fn_body`.
   - `predeclare_pattern` se invoca antes de cualquier temporal en parámetros
     `...rest` (con `free_to(rest_arr)`), parámetros desestructurados,
     `VarDecl`, `ForInit::Var`, `ForIn`/`ForOf` (síncrono y `is_await`, con
     `ForEachLeft::Expr` vía `emit_assign_target`) y `catch (p)`.
   - `emit_obj_prop_get_into` unifica la lectura de propiedades y la exclusión
     única (`TO_PROP_KEY`) en `PatternKind::Object` y `ExprKind::Object`.
3. **`crates/negu-vm/src/{lib.rs, stdlib2.rs}`:**
   - `proxy_parts` pasa a `pub(crate)`.
   - Nuevos helpers `parse_canonical_index`, `did_unwind`,
     `coerce_property_key_val`, `write_prop_strict` (incluyendo rechazo
     `TypeError` en índices y `length` de solo lectura sobre wrappers de
     string), `copy_data_prop_entry`, `copy_string_indices` y
     `copy_data_properties` (saltando claves excluidas/privadas antes de leer
     getters/`Proxy`, con `RootScope` y `self.temp`, y rutas modernas acotadas
     con `!NANO`).
   - `read_prop_value` resuelve índices canónicos en strings, wrappers de string
     y arrays (solo si `!has_own_property(oh, atom)` para respetar descriptores
     definidos vía `Object.defineProperty`).
   - `slow_get_elem` lanza `TypeError` atrapable en `null`/`undefined`,
     coerciona claves objeto con `PrimitiveHint::String` (`!NANO`), exige
     índices enteros en strings y delega primitivos no nulos en `read_prop_value`.
   - `native::OBJECT_ASSIGN` aplica `ToObject` (rechazando `null`/`undefined`)
     y reutiliza `copy_data_properties` en modo estricto (`use_set_strict = true`).

## Evidencia

- **Pruebas de regresión nuevas** en
  `crates/negu-engine/tests/semantics_regression.rs` (`21/21 ok`, las 3 nuevas
  fallaban antes del cambio):
  - `var_in_blocks_hoists_to_function_and_static_block_and_catch_annex_b`
  - `destructuring_and_rest_params_do_not_clobber_registers`
  - `object_rest_spread_assign_and_computed_keys`
- **Arnés oficial de Octane (`base.js` + `richards.js` + `deltablue.js`) en `negu run`:**
  de `RESULT Richards: NaN` / `SCORE: NaN` a:
  - `RESULT Richards: 289`
  - `RESULT DeltaBlue: 367`
  - `SCORE: 325` (`rc = 0`)
- **Corpus diferencial de 3 vías** (`tests/differential/corpus.js`, ampliado a
  `57` casos): `quickjs-ng v0.19.0 == negu run == negu build --target native`,
  **diff `0 B`**.
- **Test262 (`tc39/test262` `3bdf15a6e251`):**
  - 17 directorios base: `13 755` → **`14 551 passed / 15 660 failed / 1 051 skipped / 0 crashed`**
    (`48.16%`, **`+796` netos**).
  - 31 directorios ampliados: `15 615` → **`16 409 passed / 20 739 failed / 1 052 skipped / 0 crashed`**
    (`44.17%`, **`+794` netos**, `0 crashed`).
  - Passlist actualizada `conformance/regression_passlist.txt`: **`16 409 / 16 409` aprobadas, `0` regresiones**.
  - **Transparencia sobre 14 falsos positivos retirados** (de la passlist previa
    de `15 615`): 2 en `built-ins/TypedArray/prototype/Symbol.toStringTag/`
    (`invoked-as-accessor.js` y `BigInt/invoked-as-accessor.js`) y 12 en
    `language/{expressions,statements}/class/elements/*direct-eval-contains-superproperty-2.js`.
    Todos pasaban antes únicamente porque `slow_get_elem` devolvía `undefined`
    en lugar de lanzar `TypeError` al indexar `undefined` (por falta aún de la
    jerarquía `%TypedArray%` y del *home object* `super` en `eval` directo de
    campos de clase). Por tanto, el avance real es de **`+808`** pruebas nuevas
    aprobadas.
- **Aislamiento Nano y backend AOT:**
  - `cargo build --release -p negu-engine --no-default-features --features nano --example nano`
    + `bash benchmarks/experiments/check-nano-symbols.sh target/release/examples/nano`:
    **OK** (sin fuga de símbolos T1 ni modernos).
  - `cargo test --manifest-path backends/negu-aot/Cargo.toml --release`:
    `differential_aot` `2/2`, `negu-aot-mir` `2/2`.
- **Verificación obligatoria (`AGENTS.md` §6):**
  - `cargo fmt --all --check` — OK
  - `cargo clippy --workspace --all-targets -- -D warnings` — OK
  - `cargo test --workspace` — OK (`21/21` `semantics_regression`)
  - `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`
    (también con `--features nano` y `--features intl`) — OK
  - `cargo build --workspace` — OK
- **Invariantes:** `Cargo.lock` raíz con `0` dependencias externas (`source = `);
  `unsafe` aislado exclusivamente en `crates/negu-ffi/src/abi.rs` y
  `backends/negu-aot/crates/negu-aot-rt/src/abi.rs`.

## Consecuencias

- Las declaraciones `var` en bloques, bucles (incluyendo condiciones `&&`/`||`),
  `catch (e)` (Annex B.3.5) y `static {}`, los parámetros `...rest`, la
  desestructuración rest de objetos y `Object.assign` con getters/strings/Proxy
  cumplen la semántica ECMA-262 y desbloquean puntajes numéricos en Octane.
- Los 3 opcodes nuevos son retrocompatibles con `.nbc` v1.0/v1.1/v1.2 y no
  afectan la ABI C ni el aislamiento del perfil Nano.
- **Brechas relacionadas que siguen abiertas:**
  - `OrdinaryOwnPropertyKeys` / `own_enumerable_keys` preserva orden de
    inserción en vez de ordenar índices numéricos antes de claves string
    (p. ej. `Object.assign({}, { a: 42, b: 2 }, "xy")` produce orden de claves
    `a, b, 0, 1` en `JSON.stringify`).
  - Falta la jerarquía intrínseca `%TypedArray%` (`TypedArray.prototype`).
  - Falta propagación de *home object* `super` en `eval` directo dentro de
    campos de clase derivados.
