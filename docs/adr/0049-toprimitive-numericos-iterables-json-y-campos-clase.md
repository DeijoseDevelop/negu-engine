# ADR-0049: `ToPrimitive` completo, literales numéricos en `Number()`, iterables en `arguments`/spread, getters en JSON y `this` en campos de clase

- **Estado:** aceptado
- **Fecha:** 2026-12-26
- **Fase del roadmap:** 5–6 (consolidación previa a Fase 7)
- **Especificación v4.0:** §08, §15, §18, §20

## Contexto

La auditoría externa sobre `061a232` detectó cinco fuentes de resultados
incorrectos silenciosos (sin lanzar error):

1. **Aritmética y comparaciones sin `ToPrimitive`/`valueOf`:**
   `new Date(1000) - new Date(0)` devolvía `NaN`, lo que impedía puntajes
   válidos en Octane. Además, `coerce_primitive` hacía cortocircuito en
   `ObjectKind::PrimitiveWrapper`, ignorando `[Symbol.toPrimitive]` y
   `valueOf` personalizados; `slow_num_binop`, `slow_cmp`, `slow_bitop`,
   `NEG`, `POS`, `BIT_NOT` y `EQ`/`NE` no invocaban `coerce_primitive`.
2. **Conversión `StringToNumber` incompleta:** `ops::to_number` delegaba en
   `str::parse::<f64>()` de Rust, por lo que `Number("0x1F")`,
   `Number("0b101")`, `Number("0o77")` y `+" 0x10 "` devolvían `NaN`,
   mientras que `"inf"` o `"1_0"` se aceptaban incorrectamente.
3. **`arguments` y `[...x]` no iterables:** `for (const x of arguments)` y
   `[...arguments]` fallaban porque `Array.prototype.values` /
   `[Symbol.iterator]` no existían, `op::LD_ARGS` no adjuntaba
   `[Symbol.iterator]`, y `op::ARRAY_SPREAD` solo soportaba arreglos densos
   y cadenas.
4. **`JSON.stringify` ignoraba getters y `Proxy`**, y `JSON.parse` carecía
   de soporte para `reviver`.
5. **Arrows en campos de clase con `this === undefined`:**
   `hir::Analyzer::visit_class` analizaba los inicializadores de campos de
   instancia en el ámbito externo en lugar del `FnFrame` del constructor
   (explícito o sintético), omitiendo la captura de `this`.

## Opciones consideradas

### Opción A: parches puntuales solo para `Date` y `arguments`

- Menor alcance, pero dejaba rotos `valueOf`/`[Symbol.toPrimitive]` en
  objetos ordinarios, `[...set]`, `Array.prototype.{values,keys,entries,flatMap}`,
  getters en JSON y `Number("0b101")`.

### Opción B: semántica ECMA-262 general en núcleo `#![no_std]` sin tocar Nano

- Añadir `DATE_TO_PRIMITIVE` (`NativeFnId(469)`) y
  `ARRAY_VALUES`/`KEYS`/`ENTRIES`/`ITER_NEXT`/`FLAT_MAP` (`470`–`474`),
  alojando `array_values_fn` en `ModernIntrinsics` para no alterar la tabla
  de handles de Nano.
- Refactorizar `coerce_primitive` con `PrimitiveHint::{Default, Number, String}`,
  eliminando el cortocircuito de `PrimitiveWrapper`, respetando
  `[Symbol.toPrimitive]` y `OrdinaryToPrimitive`, y lanzando `TypeError`
  atrapable si no se obtiene un primitivo. Enlazarlo en `slow_add`,
  `slow_num_binop`, `slow_cmp`, `slow_bitop`, `NEG`, `POS`, `BIT_NOT`,
  `EQ`/`NE` (`abstract_eq_eval`) y `ctor_number`, enraizando `lhs` en
  `self.temp` y verificando `reload_frame`.
- Implementar `parse_js_string_number` (`#![no_std]`) con recorte de
  espacios ECMA-262, prefijos `0x`/`0b`/`0o` sin signo y validación estricta
  de sintaxis decimal.
- Adjuntar `modern.array_values_fn` en `op::LD_ARGS` (`!NANO`) y ampliar
  `op::ARRAY_SPREAD` con `spread_iterable_into` (`[Symbol.iterator]`, `Map`,
  `Set`, `TypedArray` y `TypeError` si no es iterable).
- Usar `read_prop_value` (y `proxy_own_keys` en `Proxy`) en
  `json_serialize_val`, e implementar `json_parse_revive` (límite de
  profundidad `256`).
- Analizar inicializadores de instancia en `hir::Analyzer::visit_class`
  dentro del `FnFrame` del constructor explícito o sintético bajo
  `(c.span.start, c.span.end)`.

### Opción C: posponer hasta después de Fase 7

- Descartada: mantenía resultados incorrectos silenciosos en código estándar.

## Decisión

Se adopta la **Opción B**. Nano conserva intacta su tabla de capa 1
(`array_values_fn` y `[Symbol.toPrimitive]` viven en `ModernIntrinsics` /
capa 2 y se protegen con `!NANO`).

## Evidencia

Pruebas nuevas en `crates/negu-engine/tests/semantics_regression.rs`:

- `top_primitive_value_of_and_number_parsing_match_ecmascript`: valida
  `new Date(1000) - new Date(0) === 1000`, `new Date(0) + ""`, `valueOf`,
  `toString`, `[Symbol.toPrimitive]`, `new Number` con `valueOf` sobreescrito,
  `TypeError` al no producir primitivo o convertir `Symbol`, `Number("0x1F")`,
  `Number("0b101")`, `Number("0o77")`, `+" 0x10 "`, `""`, `"   "`,
  `NaN` para `"0x"`/`"inf"`/`"1_0"` e `±Infinity`.
- `arguments_iterables_json_getters_reviver_and_class_field_arrows`: valida
  `for..of arguments`, `[...arguments]`, `Array.prototype.{values,keys,entries,flatMap}`,
  `[...new Set(...)]`, getters en `JSON.stringify` (incl. error propagado y
  `Proxy`), `JSON.parse` con `reviver` y `h = () => this.x` en clases sin
  constructor, con constructor explícito y subclases (`extends`).

La matriz completa de verificación (`fmt`, `clippy -D warnings`,
`test --workspace`, `embedder_safety` release, `nano,full,fixed-handles`,
3 modos `wasm32`, `build --workspace` y `backends/negu-aot`) se ejecuta antes
del commit.

## Consecuencias

- Las operaciones aritméticas, comparaciones, unarias, `==` y `Number()`
  respetan `ToPrimitive` y `Date.prototype[Symbol.toPrimitive]`.
- `arguments`, arreglos y colecciones son iterables en `for..of` y spread.
- `JSON.stringify` invoca getters y traps de `Proxy`; `JSON.parse` soporta
  `reviver`.
- Los campos de clase inicializados con arrow functions capturan `this`
  correctamente.
- Cero dependencias nuevas, cero `unsafe` añadido y `ObjectKind <= 16 B`.
