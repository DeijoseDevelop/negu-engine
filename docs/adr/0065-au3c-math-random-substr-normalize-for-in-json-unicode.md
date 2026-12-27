# ADR-0065: `Math.random`, `substr`, `normalize`, `for..in`, errores `JSON.parse` e iteración Unicode (AU3-C)

- **Estado:** aceptado
- **Fecha:** 2026-12-27
- **Fase del roadmap:** Auditoría prioritaria (AU3-C, cierre de AU3, previa a Fase 7)
- **Especificación v4.0:** §§7, 9, 10, 14, 18

## Contexto

Con AU3-A (`ADR-0063`) y AU3-B (`ADR-0064`) resueltos, quedaban seis carencias funcionales en el lote AU3-C que bloqueaban bibliotecas reales y divergían frente a ECMAScript:

1. **AU3.2 (`Math.random`):** ausente; el núcleo `#![no_std]` no debe acceder al sistema operativo ni a fuentes de entropía globales.
2. **AU3.4 (`String.prototype.substr`):** ausente (función heredada de Annex B §B.2.2.1 usada por bibliotecas existentes).
3. **AU3.5 (`String.prototype.normalize`):** ausente (`NFC`/`NFD`/`NFKC`/`NFKD` y `RangeError` ante forma inválida).
4. **AU3.8 (`for..in`):** solo recorría claves enumerables propias, sin caminar la cadena de prototipos, sin sombreado por propiedades propias no enumerables, sin índices de strings y sin traps de `Proxy`. Al corregir `for..in`, quedó expuesto además que `def_native` y las propiedades `constructor` de los prototipos integrados estaban marcadas como enumerables (`PropertyAttrs::DATA_DEFAULT`) en lugar de `PropertyAttrs::NON_ENUM` (ECMA-262 §17).
5. **AU3.10 (`JSON.parse`):** convertía `BuiltinError::Throw(SyntaxError, ...)` en `TypeError` mediante `map_builtin_err` y usaba `ops::to_string_lossy` en lugar de `string_argument` (perdiendo excepciones de `toString()`). Lo mismo afectaba a `String.prototype.repeat` y a la rama Nano de `JSON.stringify`.
6. **AU3.11 (iteración Unicode de strings):** `for..of`, `ARRAY_SPREAD`, `iterable_array`, `spread_iterable_into`, `collect_iterable_for_ctor` y `string_iter_next` dividían en unidades UTF-16 o pasaban por `to_utf8_lossy().chars()`, rompiendo pares sustitutos (`"A😀B"`) o corrompiendo sustitutos aislados a `U+FFFD`.

## Opciones consideradas

### Opción A: añadir dependencias externas (`rand`, `unicode-normalization`) o leer `/dev/urandom` desde el núcleo

- Viola los invariantes de cero dependencias externas en el workspace raíz y núcleo `#![no_std]` independiente del host (`AGENTS.md` §1, §3.2 y §3.7).
- Descartada.

### Opción B: capacidades inyectadas por el host y tablas Unicode generadas en `#![no_std]` (capa 2)

- **`Math.random` (`native::MATH_RANDOM = 568`):** se añade `rng: Option<Rc<dyn Fn() -> f64>>`, `set_random` y `next_random` en `VmContext` (y `Nano::set_random` en `negu-engine`). `negu_builtins::math::normalize_random` acota la salida al intervalo `[0, 1)` (convirtiendo `NaN`, negativos e infinitos a `0.0` y reduciendo `>= 1.0` a parte fraccionaria). Sin RNG inyectado por el host, `Math.random()` lanza un `TypeError` controlado (`"Math.random requiere una fuente RNG inyectada por el host"`). El CLI (`negu-cli`) y el runtime AOT (`negu-aot-rt`) inyectan un SplitMix64 sembrado desde `/dev/urandom` (con respaldo en hora+PID); `negu-test262` y `gc_rooting_zeal` inyectan fuentes deterministas reproducibles.
- **`String.prototype.substr` (`native::STRING_SUBSTR = 569`):** se registra en capa 1 como compatibilidad Annex B §B.2.2.1 con `negu_builtins::string::substr_range` (inicio negativo, longitud omitida, `NaN`, infinitos y longitudes no positivas).
- **`String.prototype.normalize` (`native::STRING_NORMALIZE = 570`):** se registra únicamente en capa 2 (`layer2.rs` / `call_native_layer2`) para que Nano aislado no enlace las tablas Unicode; se añade `|negu_builtins::unicode_norm::` a `benchmarks/experiments/check-nano-symbols.sh`. Las tablas estáticas (`crates/negu-builtins/src/unicode_norm.rs`, `#![no_std]`) se generan con `scripts/gen_unicode_norm.py` a partir de Python `unicodedata` (**Unicode `16.0.0`**), incluyendo las 16 excepciones canónicas con `NFKD != NFD` en `COMPAT_OVERRIDES` y preservando sustitutos aislados UTF-16. Forma por defecto `"NFC"`; cualquier forma distinta de `"NFC"|"NFD"|"NFKC"|"NFKD"` lanza `RangeError`.
- **`for..in` y atributos de prototipos integrados:** se extrae `#[inline(never)] fn collect_for_in_keys` en `crates/negu-vm/src/lib.rs` (límite de 256 pasos de prototipo, `BTreeSet<AtomId>` con todas las claves propias vistas para sombreado, soporte de strings `"0".."len-1"`, `Proxy` con traps `ownKeys`/`getOwnPropertyDescriptor`/`getPrototypeOf`, enraizamiento completo y manejo de unwind en `op::FOR_IN_INIT`). `def_native` y las propiedades `constructor` en prototipos integrados de capa 1 y capa 2 pasan a `PropertyAttrs::NON_ENUM` (ECMA-262 §17).
- **Errores reales en `JSON.parse`, `JSON.stringify` (Nano) y `String.prototype.repeat`:** `JSON_PARSE` usa `string_argument` con guarda de unwind y los tres propagan `BuiltinError::Throw(kind, msg)` vía `throw_new_error`. En `STRING_REPEAT`, `ToIntegerOrInfinity` convierte `NaN`/`0`/`-0.5` en `0` y solo lanza `RangeError` ante `±Infinity` o entero truncado `< 0.0`.
- **Iteración Unicode unificada:** `negu_builtins::string::next_utf16_codepoint` se reutiliza en `FOR_OF_NEXT`, `ARRAY_SPREAD`, `iterable_array`, `spread_iterable_into`, `collect_iterable_for_ctor` y `string_iter_next`. `copy_string_indices` (`{...str}`) se mantiene por unidades UTF-16 conforme a ECMA-262.

## Decisión

Se adopta la **Opción B**.

## Evidencia

- **Tablas Unicode `16.0.0`:** verificación exhaustiva mediante Python `unicodedata.normalize` sobre los `1 114 112` puntos de código `0..=0x10FFFF` (excluyendo sustitutos) × 4 formas (`NFC`, `NFD`, `NFKC`, `NFKD`) + secuencias Hangul, reordenamiento CCC y bloqueo: **0 discrepancias** (`16` `COMPAT_OVERRIDES`). Tests unitarios en `crates/negu-builtins/src/lib.rs` (`unicode_norm_covers_forms_overrides_hangul_and_surrogates`, `math_random_and_string_helpers`).
- **Coste en binario (medido en Linux x86-64):**
  - Tablas estáticas `unicode_norm` aproximadas en `.rodata`: `75 426 B`; código `normalize_utf16` (`0x1195` = `4 501 B`) + `grow_one` (`0x64` = `100 B`) en `target/release/negu` → **`~80 027 B` (`~78,2 KiB`)**, bajo el umbral de `120 KiB`.
  - `negu` (`release-size`): `1 681 720 B`.
  - Nano aislado (`target/release/examples/nano`, release): `1 240 544 B` (`+23 216 B` frente a `1 217 328 B` en `2fe866b` por `for..in`, `substr`, `Math.random`, atributos no enumerables, errores `JSON.parse` y `next_utf16_codepoint`), **0 símbolos** de `unicode_norm`, `Tier1State` ni capa 2 (`check-nano-symbols.sh` en verde).
  - Smoke en Nano aislado: `NANO_AU3C=de|4|1,2,1|0,b,a|SyntaxError` y `NANO_RAND_ERR=TypeError`.
- **Pruebas y paridad:**
  - Las 5 puertas de `AGENTS.md §6` en verde (`fmt`, `clippy -D warnings`, `test --workspace`, `wasm32`, `build --workspace`).
  - `audit_au3` `13/13` en debug y release; `gc_rooting_zeal` `9/9` (con RNG determinista `0.5` en el arnés); `deopt_contract` `3/3` (`--features nano,full`).
  - AOT (`backends/negu-aot` release): `differential_aot` `2/2`, `negu-aot-mir` `2/2`.
  - **Diferencial de 3 vías (`tests/differential/corpus.js`, sección 31 `au3c_compat`, `73` líneas):** `0 B` de diferencia entre `quickjs-ng v0.19.0`, `negu run --tier t0`, `negu run --tier t1` y `negu build --target native`.
  - **Test262 ratchet (`conformance/regression_passlist.txt`):** la primera corrida detectó `23047/23048` (`built-ins/String/prototype/repeat/count-coerced-to-zero-returns-empty-string.js`, causado por tratar `NaN` como `RangeError` en `STRING_REPEAT`); tras aplicar `ToIntegerOrInfinity`, la corrida final cerró en **`23048/23048 aprobadas, 0 regresiones`**.
- **Cierre consolidado de AU3 (AU3-A + AU3-B + AU3-C):**

| Caso | Estado | Evidencia |
|---|---|---|
| Flecha con rest y coma final | corregido y protegido | `ADR-0063` / `au3_1` |
| `Math.random` (capacidad de host) | corregido y protegido | `ADR-0065` / `au3_2` |
| `new.target` | corregido y protegido | `ADR-0064` / `au3_3` |
| `String.prototype.substr` (Annex B) | corregido y protegido | `ADR-0065` / `au3_4` |
| `String.prototype.normalize` (Unicode 16.0.0) | corregido y protegido | `ADR-0065` / `au3_5` |
| `of` y `static` contextuales | corregido y protegido | `ADR-0063` / `au3_6` |
| `extends Array`, `Map`, `Set` y `Error` | corregido y protegido | `ADR-0064` / `au3_7` |
| `for..in` (prototipos, sombreado, string, `Proxy`) | corregido y protegido | `ADR-0065` / `au3_8` |
| `{__proto__: x}` vs `["__proto__"]` | corregido y protegido | `ADR-0063` / `au3_9` |
| `JSON.parse` (`SyntaxError` y `toString`/reviver) | corregido y protegido | `ADR-0065` / `au3_10` |
| Iteración Unicode de strings y sustitutos aislados | corregido y protegido | `ADR-0065` / `au3_11` |
| Anidamiento de funciones y cadenas `.then()` largas | corregido y protegido | `ADR-0063` / `au3_12` |
| Desestructuración profunda en subproceso (1 MiB) | corregido y protegido | `ADR-0063` / `au3_13` |

## Consecuencias

- El núcleo permanece `#![no_std]` con cero dependencias externas y sin acceso al sistema operativo para entropía. Los hosts embebidos que no inyecten RNG reciben un `TypeError` determinista en `Math.random()`.
- `String.prototype.substr` queda documentado como compatibilidad heredada de Annex B §B.2.2.1 disponible en todos los perfiles.
- `String.prototype.normalize` solo aumenta el binario cuando se incluye capa 2 (`~78,2 KiB`); Nano aislado queda completamente libre de sus tablas.
- `Object.keys`, `for..in` y `Reflect` dejan de exponer métodos y propiedades `constructor` de prototipos integrados como enumerables.
- No se altera `ObjectKind` (mantiene el `assert!(size_of::<ObjectKind>() <= 24)` en `negu-gc`) ni la ABI C.
