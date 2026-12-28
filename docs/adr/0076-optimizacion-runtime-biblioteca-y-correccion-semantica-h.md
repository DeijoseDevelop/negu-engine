# ADR-0076: Optimización del runtime, biblioteca y correcciones semánticas H1–H6

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (Entrega 4, etapa H: `H1`–`H6`)
- **Especificación v4.0:** §§14, 15, 16, 17, 20, 21

## Contexto

La inspección directa de las familias `H1`–`H6` y de las 3 bibliotecas pendientes de `tests/libraries/` (`ini`, `big.js`, `decimal.js`, `ADR-0066`) reveló cuatro defectos concretos de impacto transversal:
1. **`H1` (`crates/negu-runtime/src/shape.rs`):** `ShapeTable::try_set_prototype` clonaba siempre una shape nueva incluso cuando el objeto origen no tenía propiedades ni era diccionario (`Object.setPrototypeOf({}, proto)` repetido generaba `2 370` shapes en `h1_shapes_proto` y `1 017` en `runtime_stdlib_h`).
2. **`H3` (`crates/negu-runtime/src/atom.rs`):** `AtomTable::intern_str` y `lookup_str` construían un `JsString::from_utf8` (`Vec<u8>`) en cada consulta, incluso en aciertos ASCII.
3. **`H4` (`crates/negu-compiler/src/hir.rs`):** `Analyzer::visit_function_with_fields` declaraba incondicionalmente `f.name` en el ámbito hijo incluso para `StmtKind::FunctionDecl`, impidiendo detectar autorreferencias capturadas en el ámbito padre (`function outer() { function F() { return this instanceof F; } return F; }`). Bloqueaba `big.js` y `decimal.js`.
4. **`H6` (`crates/negu-builtins/src/regexp.rs`, `crates/negu-vm/src/lib.rs`, `stdlib2.rs`):**
   - `RegExp` interpretaba siempre `\1`..`\9` como `Node::Backref` de un dígito sin contar capturas totales ni aplicar escapes octales/decimales heredados (Annex B, modo no-Unicode), corrompiendo `/\1/g` y `/\2.../g` en `ini.js`.
   - `op::IN` y `op::INSTANCEOF` lanzaban `VmError::TypeError` no atrapable; además `op::INSTANCEOF` omitía `Symbol.hasInstance`, la validación de invocabilidad y la validación de `.prototype` objeto.
   - `json_serialize_val` no consultaba `check_interrupt()` dentro del bucle de serialización.

## Opciones consideradas

### Opción A: Parches puntuales solo en las bibliotecas o en el runner

- Violaría la neutralidad y ocultaría defectos reales de ECMAScript presentes también en Test262. Descartada.

### Opción B: Inicialización diferida completa de intrínsecos

- Evaluada frente a la línea base de `runtime_profile`: el heap inicial de un contexto Core vacío es `68 584 B` y `496` shapes (ya reducido el coste ocioso total de `674.80` a `450.80 KiB/ctx` por `ADR-0075`). Diferir intrínsecos introduciría comprobaciones en cada acceso a prototipo/constructor y riesgos de orden/identidad de descriptores sin evidencia de que los `68 KiB` iniciales sean el cuello de botella actual. Descartada por ahora.

### Opción C: Correcciones estructurales mínimas `H1`–`H6` en sus crates dueños

- Reutilizar `proto_roots` en `ShapeTable::try_set_prototype` para shapes vacías no diccionario (`H1`).
- Añadir `AtomTable::lookup_ascii` sin asignaciones para aciertos ASCII en `lookup_str`/`intern_str` (`H3`).
- Distinguir `bind_self_name: bool` en `hir::Analyzer::visit_function_with_fields` (`true` solo para `ExprKind::Function`) (`H4`).
- Añadir `count_captures` y escapes decimales/octales heredados Annex B (con rechazo explícito en `u`/`v`) en `negu-builtins/src/regexp.rs` (`H6`).
- Convertir `op::IN` y `op::INSTANCEOF` a `TypeError` atrapables con soporte de `Symbol.hasInstance`, validación de invocabilidad y lectura real de `.prototype` (manteniendo Nano sin `Symbol.hasInstance`) y añadir `check_interrupt()` en `json_serialize_val` (`H6`).

## Decisión

Se adopta la **Opción C**, preservando la inicialización eager controlada de intrínsecos (por identidad, orden y descriptores) y documentando los hallazgos adyacentes detectados al perfilar para la etapa `I` (`BigInt` postfix `k++` rechazado como `+` unario y asignación en modo no estricto al nombre propio de una `FunctionExpression`).

## Evidencia

**1. Perfil `runtime_profile` (`release`, `scripts/limit-load.sh`, `benchmarks/results/h-runtime/{before,after}.json`, medianas de 5 corridas):**

| Familia | Antes | Después | Delta tiempo | Shapes antes → después | Alloc `before_gc` / `after_gc` (`idle = 68 584 B`) |
|---|---:|---:|---:|---:|---:|
| `h1_shapes_proto` | 0.60 ms | **0.44 ms** | **-26.9 %** | 2 370 → **573 (-75.8 %)** | 123 846 / 74 646 B |
| `h2_arrays_holes` | 1.86 ms | **1.69 ms** | **-9.1 %** | 506 → 506 | 96 516 / 90 236 B |
| `h3_strings_atoms` | 1.64 ms | **1.34 ms** | **-18.0 %** | 512 → 512 | 269 200 / 77 394 B |
| `h4_closures_classes` | ERROR (`TypeError`) | **2.14 ms** | **Desbloqueada** | 496 → 519 | 542 853 / 70 390 B |
| `h5_promises_jobs` | 2.47 ms | **1.89 ms** | **-23.5 %** | 500 → 500 | 1 109 928 / 68 728 B |
| `h6_json_regexp_bigint` | 1.00 ms | **0.98 ms** | -1.9 % | 511 → 511 | 167 221 / 124 907 B |

**2. Colección independiente AU4 (`tests/libraries/run_libraries.py`, `benchmarks/results/h-runtime/libraries-{local,utc}.json` frente a `quickjs-ng v0.19.0`):**

| Entorno | Antes (`ADR-0066`) | Después (`ADR-0076`) | Cambios |
|---|---:|---:|---|
| TZ local (`-05`) | 13/17 | **16/17** | `ini`, `big.js` y `decimal.js` pasan; `dayjs` difiere únicamente porque `Date` opera en UTC-0. |
| `TZ=UTC` | 14/17 | **17/17** | Coincidencia completa con `quickjs-ng v0.19.0` en las 17 bibliotecas puras. |

**3. Pruebas específicas:**
- `negu-builtins` **4/4** (`handles_annex_b_decimal_and_octal_escapes`).
- `negu-runtime` **18/18** (`try_set_prototype_reuses_proto_root_for_empty_shape`, `ascii_lookup_and_intern_hit_without_allocating_duplicates`).
- `negu-compiler` **2/2**.
- `runtime_stdlib_h` **7/7** (`0.19 s`, 3 fallos reproducidos antes y corregidos después; GC zeal `1` e interrupción en `sort`).
- `gc_rooting_zeal` **12/12** (`1.35 s`).

## Consecuencias

- **Más fácil:** `ini`, `big.js` y `decimal.js` funcionan sin parches ni APIs de host; `Object.setPrototypeOf` sobre objetos vacíos deja de proliferar shapes; las consultas ASCII de átomos evitan asignaciones temporales; `in`/`instanceof` siguen la ruta de excepciones atrapables del lenguaje y `Symbol.hasInstance` en Core/Full.
- **Más difícil / límites:** `Date` sigue operando en UTC-0 (causa de la discrepancia de `dayjs` fuera de `TZ=UTC`); `BigInt` `k++` y la asignación no estricta al identificador de una `FunctionExpression` nombrada quedan pendientes para la etapa `I`.
- **Aislamiento:** Nano conserva `in`/`instanceof` atrapables sin incorporar `Symbol.hasInstance` ni dependencias modernas; el formato `.nbc` y la ABI C no cambian.
