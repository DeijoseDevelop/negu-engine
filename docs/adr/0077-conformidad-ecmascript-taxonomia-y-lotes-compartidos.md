# ADR-0077: Taxonomía Test262 y lotes compartidos de conformidad ECMAScript

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (Entrega 4 — Etapa `I`, consolidación previa a Fase 7)
- **Especificación v4.0:** secciones de conformidad normativa, perfiles Nano/Core/Full, separación `no_std`, `FixedNano` sin `alloc` e `Intl` opcional.

## Contexto

Tras completar las etapas `A`–`H` ([`ADR-0061`](0061-auditoria-au1-length-global-e-iterables.md)..[`ADR-0076`](0076-optimizacion-runtime-biblioteca-y-correccion-semantica-h.md)), el corredor `negu-test262` (`tc39/test262 @ 3bdf15a6e251c469fea90cc613486b84272785a7`) solo emitía conteos agregados por directorio, no permitía comparar listas de regresión contra ejecuciones previas ni clasificar fallos por categoría, flags y firma de error. Además, la base post-`H` mantenía `12 080` fallos en Core/Full (`31` directorios ampliados) y `3 405` en Nano (`17` directorios base) concentrados en unas pocas causas compartidas.

La etapa `I` exigía:

1. Repetir las comprobaciones `AU1`–`AU4` y el corpus diferencial (`I0`).
2. Listas protegidas independientes por perfil y taxonomía reproducible de fallos (`I1`–`I2`).
3. Correcciones compartidas de alto impacto (`I3`–`I4`) con pruebas de reproducción mínima que fallaran antes del parche (`conformance_i.rs`).
4. Protección de los nuevos casos aprobados sin reducir las listas históricas (`23 048` en Core/Full y `12 812` en Nano) (`I5`).
5. Ampliación de cobertura en directorios separados sin contaminar las series históricas ni la versión fijada de Test262 (`I6`).

## Opciones consideradas

### Opción A: parches puntuales por prueba o filtros adicionales en el corredor

- Reduciría el contador aparente ocultando fallos o creando rutas ad-hoc por archivo.
- Rechazada: viola la disciplina de Test262 (`conformance/test262.toml`) y no corrige las causas compartidas que afectan a cientos de pruebas.

### Opción B: materialización anticipada de `Function.prototype` en `FixedNano`

- Simplifica `op::MAKE_CLOSURE` al igualar el camino dinámico (`lib.rs`/`aot.rs`).
- Descartada para `FixedNano`: cada cierre no-flecha reserva un objeto adicional y dos tablas de propiedades, degradando el presupuesto fijo de `512 KiB` en `closures.js` (1 000 cierres retenidos).

### Opción C: taxonomía en corredor + lotes compartidos + materialización perezosa en `FixedNano` (adoptada)

- Ampliar `conformance/test262-runner/src/main.rs` con clasificación estructurada (`--failures-json`, `--compare-passlist`), conservando `conformance/vendor/test262` fijado en `3bdf15a6e251c469fea90cc613486b84272785a7`.
- Corregir causas compartidas en dos lotes (`I3` e `I4`), manteniendo `FixedNano` perezoso para `Function.prototype` y conservando `Intl` como feature aditiva documentada sin CLDR completo (`+23 840 B` en `negu` `release-size` y `+26 176 B` en `libnegu.so`).
- Cero dependencias externas nuevas en el workspace raíz y cero `unsafe` nuevo.

## Decisión

Se adopta la **Opción C**:

1. **Corredor `negu-test262` (`I1`–`I2`):** soporte de `--failures-json <ruta>` (desglose por categoría, `flags`, `features`, directorio y firmas más frecuentes), `--compare-passlist <lista>` (comunes, ganadas y perdidas) y verificación de listas independientes por perfil (`Nano` / `Core` / `Full`).
2. **Lote `I3` — causas compartidas en lenguaje y funciones:**
   - `crates/negu-vm/src/lib.rs` y `crates/negu-vm/src/aot.rs` (`op::MAKE_CLOSURE`): no crear `.prototype` en funciones flecha (`fn_flags::ARROW`), definir `fn_obj.prototype` con `PropertyAttrs(WRITABLE)` y definir `proto_obj.constructor = fn_obj` con `PropertyAttrs::NON_ENUM` **excepto** en funciones generadoras (`(c_flags & fn_flags::GENERATOR) == 0`), cuya propiedad `.prototype` debe ser un objeto plano sin propiedades propias (ECMA-262 §27.3.4).
   - `crates/negu-vm/src/fixed/vm.rs` y `crates/negu-vm/src/fixed/builtins.rs`: materialización **perezosa** de `Function.prototype` mediante `is_arrow_fn` y `ensure_fn_prototype`, respetando los atributos (`constructor` `NON_ENUM`, `prototype` `WRITABLE`) y `has_prop`/`Object.hasOwn`/`Object.getOwnPropertyDescriptor` sin penalizar `closures.js` en `512 KiB`.
   - `crates/negu-compiler/src/lexer.rs` y `parser.rs`: `TokenKind::Enum` (palabra reservada fuera de nombres de propiedad), rechazo de `import`/`export` en `bump_contextual_ident`, y soporte de `Other_ID_Start` (`\u{1885}`, `\u{1886}`, `\u{2118}`, `\u{212E}`, `\u{309B}`, `\u{309C}`) y `Other_ID_Continue` (`\u{00B7}`, `\u{0387}`, `\u{1369}..=\u{1371}`, `\u{19DA}`).
   - `crates/negu-compiler/src/codegen.rs`, `crates/negu-vm/src/lib.rs` y `crates/negu-vm/src/fixed/vm.rs`: métodos de clase no enumerables (`DEF_METHOD` flag `6`, `emit_define_computed_method`), accesores de clase no enumerables (flags `4`/`5`, `emit_define_computed_accessor(..., false)`), y `emit_discarded` usando `op::INC`/`op::DEC` (evita `+` unario sobre `BigInt` en `k++`/`k--`).
3. **Lote `I4` — familias con déficit cuantificado:**
   - `BigInt64Array` y `BigUint64Array` (`TypedArrayKind::{BigInt64, BigUint64}` en `negu-gc`, `TYPED_ARRAY_KINDS: [TypedArrayKind; 11]` y `typed_array_protos: [ObjectHandle; 11]` en `negu-builtins`, `JsBigInt::to_u64_wrapping` en `negu-runtime`, `DataView.{get,set}Big{Int,Uint}64`, IDs `572..=577` y helper compartido `typed_array_ctor_id`/`typed_array_ctor_index`). Escrituras cruzadas entre `BigInt` y `TypedArray` numérico (o viceversa) y `DataView` lanzan `TypeError` atrapable; `Atomics` rechaza `BigInt64`/`BigUint64` con `TypeError`. `size_of::<ObjectKind>()` permanece `<= 16 B`.
   - `Object.hasOwn` estático separado en `native::OBJECT_STATIC_HAS_OWN` (`571`) en capa 1 (Nano, Core, Full y `FixedNano`), independiente de `Object.prototype.hasOwnProperty` (`OBJECT_HAS_OWN`) y lanzando `TypeError` ante `null`/`undefined`.
   - `RegExp` Unicode (`crates/negu-builtins/src/regexp.rs`, `#![no_std]`): soporte de prefijos `General_Category=`/`gc=` y propiedades `Any`, `Assigned`, `ASCII_Hex_Digit`, `ID_Start`/`IDS`, `ID_Continue`/`IDC`, `Symbol`/`S`, `Separator`/`Z`, `Space_Separator`/`Zs`, `Control`/`Cc`, `Mark`/`M`, `Other`/`C`, `White_Space`/`WSpace`, `Alphabetic`/`Alpha`, `Lowercase`/`Lower` y `Uppercase`/`Upper`.
4. **Cobertura adicional `I6` y `Intl`:**
   - Se añade `dirs_module_code = ["language/module-code"]` a `conformance/test262.toml` separado de `dirs_expanded` (`31` dirs) y `dirs_aggregate`.
   - Se mantiene `conformance/vendor/test262` fijado en `3bdf15a6e251c469fea90cc613486b84272785a7`; cualquier actualización upstream futura se medirá en un commit y denominador separados.
   - `Intl` permanece como feature aditiva opt-in (`--features intl`, sin CLDR completo, coste medido previo `+23 840 B` en `negu` `release-size` y `+26 176 B` en `libnegu.so`).
5. **Listas protegidas (`I5`):**
   - Verificadas primero las listas históricas intactas (`23 048/23 048` en Core y Full; `12 812/12 812` en Nano; `0` regresiones).
   - Confirmada paridad exacta Core == Full (`27 773/27 773`) y `0` pérdidas frente a las bases históricas; se amplían `conformance/regression_passlist.txt` (`23 048 → 27 773`) y `conformance/nano_passlist.txt` (`12 812 → 13 247`), manteniendo trazables las cifras base.

## Evidencia

Mediciones ejecutadas en Linux x86-64 bajo `scripts/limit-load.sh` (`75 %` de 1 núcleo, nice 15, `MemoryHigh=2G`, `MemoryMax=3G`, sin swap, 1 trabajador). Artefactos crudos fuera de git en `benchmarks/results/i-conformance/`.

### Pruebas de reproducción (`conformance_i.rs`)

- Antes de los parches: `0/6` aprobadas.
- Después de los parches: `6/6` aprobadas en Core (default), `Nano`, `FixedNano` y `--release` (`0.01 s`).
- `size_of::<ObjectKind>() <= 16` confirmado (`gc_stress::object_kind_stays_compact_and_reports_heap_object_size`).
- `fixed_nano_runtime` (`3/3`, `23.28 s` en `--release`) y `fixed_nano_zero_alloc` (`4/4`, `23.10 s` en `--release`, `0` asignaciones globales en las 11 cargas incluida `closures` en `512 KiB`).
- `gc_rooting_zeal` (`12/12`), `runtime_stdlib_h` (`7/7`), `embedder_safety` (`4/4`).

### Resumen Test262 (`tc39/test262 @ 3bdf15a6e251`)

| Perfil y conjunto | Base ADR-0067 | Post-H (`I2`) | Post-`I3`/`I4` | Δ vs post-H | Fallidas | Omitidas | Crashes |
|---|---:|---:|---:|---:|---:|---:|---:|
| Nano (`17` dirs base) | 12 812 | 12 819 | **13 247** | **+428** | 2 977 | 15 038 | 0 |
| Core (`31` dirs ampliados) | 25 051 | 25 068 | **27 773** | **+2 705** | 9 375 | 1 052 | 0 |
| Full (`31` dirs ampliados) | 25 051 | — | **27 773** | — | 9 375 | 1 052 | 0 |

Verificación de listas históricas antes de ampliar: Core **`23 048/23 048`** (`0` pérdidas), Full **`23 048/23 048`** (`0` pérdidas), Nano **`12 812/12 812`** (`0` pérdidas). Ganancia neta frente a las listas históricas: **`+4 725`** en Core/Full (`intersección == 27 773`, `core == full`) y **`+435`** en Nano.

### Cobertura adicional `I6` (denominadores separados)

| Directorio | Core (Passed/Failed/Skipped/Crashed) | Full (Passed/Failed/Skipped/Crashed) |
|---|---:|---:|
| `built-ins/AggregateError` (`dirs_aggregate`) | `21 / 4 / 0 / 0` | `21 / 4 / 0 / 0` |
| `language/module-code` (`dirs_module_code`) | `114 / 220 / 267 / 0` | `114 / 220 / 267 / 0` |

### Core ampliado por directorio (post-H → post-`I3`/`I4`)

| Directorio | Post-H | Post-`I3`/`I4` | Δ | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|---:|---:|
| `built-ins/Array` | 2 469 | 2 538 | +69 | 556 | 0 | 0 |
| `built-ins/ArrayBuffer` | 53 | 53 | +0 | 169 | 0 | 0 |
| `built-ins/BigInt` | 33 | 34 | +1 | 43 | 0 | 0 |
| `built-ins/Boolean` | 44 | 44 | +0 | 7 | 0 | 0 |
| `built-ins/DataView` | 202 | 216 | +14 | 344 | 0 | 0 |
| `built-ins/Date` | 409 | 409 | +0 | 205 | 0 | 0 |
| `built-ins/Error` | 51 | 53 | +2 | 40 | 0 | 0 |
| `built-ins/Function` | 319 | 323 | +4 | 186 | 0 | 0 |
| `built-ins/JSON` | 101 | 107 | +6 | 59 | 0 | 0 |
| `built-ins/Map` | 124 | 128 | +4 | 79 | 0 | 0 |
| `built-ins/Math` | 246 | 246 | +0 | 81 | 0 | 0 |
| `built-ins/Number` | 248 | 249 | +1 | 91 | 0 | 0 |
| `built-ins/Object` | 3 027 | 3 097 | +70 | 318 | 0 | 0 |
| `built-ins/Promise` | 451 | 459 | +8 | 277 | 0 | 0 |
| `built-ins/Proxy` | 110 | 117 | +7 | 193 | 1 | 0 |
| `built-ins/Reflect` | 90 | 95 | +5 | 58 | 0 | 0 |
| `built-ins/RegExp` | 564 | 598 | +34 | 1 299 | 0 | 0 |
| `built-ins/Set` | 333 | 336 | +3 | 48 | 0 | 0 |
| `built-ins/String` | 872 | 910 | +38 | 328 | 0 | 0 |
| `built-ins/Symbol` | 32 | 32 | +0 | 66 | 0 | 0 |
| `built-ins/TypedArray` | 580 | 919 | +339 | 534 | 0 | 0 |
| `built-ins/WeakMap` | 55 | 55 | +0 | 86 | 0 | 0 |
| `built-ins/WeakSet` | 35 | 35 | +0 | 50 | 0 | 0 |
| `language/block-scope` | 48 | 48 | +0 | 97 | 0 | 0 |
| `language/comments` | 41 | 41 | +0 | 11 | 0 | 0 |
| `language/expressions` | 7 280 | 8 315 | +1 035 | 1 901 | 1 025 | 0 |
| `language/function-code` | 207 | 207 | +0 | 10 | 0 | 0 |
| `language/identifiers` | 199 | 206 | +7 | 62 | 0 | 0 |
| `language/literals` | 261 | 261 | +0 | 275 | 0 | 0 |
| `language/statements` | 6 480 | 7 537 | +1 057 | 1 894 | 26 | 0 |
| `language/types` | 104 | 105 | +1 | 8 | 0 | 0 |

### Nano por directorio (post-H → post-`I3`/`I4`)

| Directorio | Post-H | Post-`I3`/`I4` | Δ | Failed | Skipped | Crashed |
|---|---:|---:|---:|---:|---:|---:|
| `built-ins/Array` | 2 300 | 2 352 | +52 | 388 | 354 | 0 |
| `built-ins/Boolean` | 38 | 38 | +0 | 8 | 5 | 0 |
| `built-ins/Error` | 35 | 36 | +1 | 36 | 21 | 0 |
| `built-ins/Function` | 190 | 190 | +0 | 212 | 107 | 0 |
| `built-ins/JSON` | 68 | 69 | +1 | 59 | 38 | 0 |
| `built-ins/Math` | 245 | 245 | +0 | 42 | 40 | 0 |
| `built-ins/Number` | 237 | 238 | +1 | 75 | 27 | 0 |
| `built-ins/Object` | 2 742 | 2 801 | +59 | 416 | 198 | 0 |
| `built-ins/String` | 680 | 689 | +9 | 280 | 269 | 0 |
| `language/block-scope` | 48 | 48 | +0 | 46 | 51 | 0 |
| `language/comments` | 39 | 39 | +0 | 11 | 2 | 0 |
| `language/expressions` | 3 377 | 3 511 | +134 | 541 | 7 189 | 0 |
| `language/function-code` | 179 | 179 | +0 | 38 | 0 | 0 |
| `language/identifiers` | 169 | 176 | +7 | 32 | 60 | 0 |
| `language/literals` | 193 | 193 | +0 | 87 | 256 | 0 |
| `language/statements` | 2 175 | 2 338 | +163 | 702 | 6 417 | 0 |
| `language/types` | 104 | 105 | +1 | 4 | 4 | 0 |

### Taxonomía de fallos (`I2`, post-H → post-`I3`/`I4`)

- **Core (`12 080 → 9 375`, `-2 705`):** `uncaught:Error` `5 674 → 4 617` (`-1 057`), `syntax_error` `1 598 → 622` (`-976`), `uncaught:ReferenceError` `920 → 368` (`-552`), `async_rejected` `1 076 → 1 006` (`-70`), `uncaught:SyntaxError` `654 → 618` (`-36`), `wrong_negative_error` `1 086 → 1 074` (`-12`), `uncaught:TypeError` `950 → 947` (`-3`), `budget_exceeded` `62 → 63` (`+1`), `oom` `14`, `async_not_settled` `17`, `other_error` `9`, `uncaught:RangeError` `10`, `vm_type_error` `7`, `expected_negative_succeeded` `3`.
- **Nano (`3 405 → 2 977`, `-428`):** `uncaught:Error` `1 215 → 865` (`-350`), `uncaught:TypeError` `610 → 542` (`-68`), `wrong_negative_error` `370 → 365` (`-5`), `syntax_error` `390 → 386` (`-4`), `uncaught:ReferenceError` `778 → 777` (`-1`), `budget_exceeded` `16`, `oom` `11`, `uncaught:RangeError` `8`, `vm_type_error` `5`, `other_error` `2`.
- **Deuda principal remanente (Core):** errores tempranos de sintaxis (`wrong_negative_error`, `1 068`), aserciones de `TypeError`/`Test262Error` no lanzados (`704` + `597`), propiedades Unicode faltantes en `RegExp` (`455`), `el valor no es invocable` (`417`), ausencia de helper `$262` de realms en el corredor (`327`), sentencia `with` (`253`), `async-generator` / `yield*` (`228` + `110` + `102` + `96`) y desestructuración en parámetros flecha (`89`). En Nano, los fallos incluyen APIs modernas ausentes por perfil (`eval` `276`, `Date` `145`, `RegExp` `118`, `Uint8Array` `83`, `Symbol` `32`) y `compilador deshabilitado` (`167`).
- **Desglose `flags` en Core (`9 375` fallidas):** `sloppy: 9 214`, `async: 1 142`, `strict: 161`, `module: 18`, `raw: 6`.

### Compatibilidad práctica (`AU4`) y corpus diferencial (`I0`)

- `tests/libraries/run_libraries.py` frente a `quickjs-ng v0.19.0`: **`16/17`** local (solo `dayjs` difiere por operar `Date` en UTC-0) y **`17/17`** en `TZ=UTC`.
- `tests/differential/corpus.js`: **`73`** líneas, **`0 B`** de diferencia entre `quickjs-ng v0.19.0`, `negu run --tier t0` y `negu run --tier t1`.

## Consecuencias

- **Más fácil:** detectar regresiones por categoría/firma y proteger `+4 725` casos nuevos en Core/Full y `+435` en Nano con listas independientes (`27 773` y `13 247`).
- **Preservado:** `FixedNano` mantiene la creación de cierres libre de `.prototype` anticipado y `0` asignaciones globales en `[32..512] KiB`; `ObjectKind <= 16 B`; `Core` y `Full` comparten paridad funcional exacta (`27 773 == 27 773`).
- **Pendiente (no resuelto aquí):** conformidad completa ECMAScript, `$262` realms en el corredor, `with`, desestructuración completa de parámetros flecha, `async-generator` `yield*`, propiedades Unicode restantes de `RegExp` (incl. `Script`/sets `v`), `Intl` con CLDR completo y la asignación a nombre propio de `FunctionExpression` en modo descuidado (nota heredada de `H`).
