# ADR-0108: Ampliación del corpus independiente de bibliotecas puras a 50 paquetes

- **Estado:** propuesto
- **Fecha:** 2026-12-29
- **Contexto del plan:** Etapa 3B (`AC5` corpus de bibliotecas JS puras `19 → 50`)

## 1. Contexto

Antes de esta etapa, el corpus independiente `AU4` (`tests/libraries/manifest.json`) reunía 19 bibliotecas activas (más `semver` omitido por requerir grafo `require` de Node.js). Para validar Negu Engine frente a código real diverso —parsers, validadores, aritmética arbitraria, hashing, estructuras, inmutabilidad, eventos y gestión de estado— sin añadir polyfills de Node.js, DOM, red ni sistema de archivos (`AGENTS.md` §1 y §9), el plan maestro exige ampliar el corpus a 50 bibliotecas JavaScript puras fijadas por versión exacta y SHA-256.

## 2. Opciones consideradas

1. **Añadir paquetes con múltiples archivos usando un cargador CommonJS con polyfills de Node:** aumentaría la variedad superficial, pero violaría la disciplina del núcleo independiente y mezclaría errores de polyfill con errores del motor.
2. **Seleccionar exclusivamente paquetes de un solo archivo CJS/UMD sin dependencias externas ni APIs de host (`capabilities: ["print"]` o `["print", "Date"]`), fijados por SHA-256 en `tests/libraries/manifest.json`:** exige auditar cada tarball antes de incorporarlo, pero garantiza reproducibilidad y que todo fallo frente a `quickjs-ng` revele un defecto real del motor.

## 3. Decisión

Se adopta la **opción 2**, incorporando 31 bibliotecas puras adicionales (total **50 activas** + `semver` omitido) con licencias permisivas (`MIT`, `ISC`, `BSD-3-Clause`, `Apache-2.0`) en los dominios:

- **Texto, plantillas y parsing:** `ini`, `mustache`, `marked`, `expr-eval`, `js-yaml`, `papaparse`, `lz-string`, `escape-html`, `slugify`, `json5`, `smol-toml`, `acorn`, `punycode`, `querystringify`, `diff`.
- **Validación y redes/esquemas:** `ajv`, `validator`, `ipaddr.js`.
- **Fechas, tiempo, números, matemáticas y codificación/hashing:** `ms`, `dayjs`, `fecha`, `bytes`, `human-format`, `big.js`, `decimal.js`, `bignumber.js`, `fraction.js`, `complex.js`, `crc-32`, `js-sha256`, `js-base64`, `base64-js`, `ieee754`, `mersenne-twister`.
- **Clonado, comparación, inmutabilidad, colecciones, eventos y estado:** `fast-deep-equal`, `dequal`, `dlv`, `dset`, `klona`, `deepmerge`, `flatted`, `fast-json-stable-stringify`, `underscore`, `clsx`, `fast-sort`, `mitt`, `eventemitter3`, `immer`, `mutative`, `redux`.

La ampliación descubrió tres defectos reales en Negu, cada uno reproducido primero con prueba de regresión en `crates/negu-engine/tests/semantics_regression.rs` y corregido sin romper el formato `.nbc` v1.2 ni las invariantes de `AGENTS.md` §3:

1. **`Object.prototype.toString.call(new Date(0))` devolvía `"[object Number]"`** (detectado por `fecha@4.2.3`): `Date` comparte `ObjectKind::PrimitiveWrapper(f64)`. Se distingue mediante `instance_of(oh, date_proto)` en `!NANO` (`crates/negu-vm/src/lib.rs`), manteniendo `new Number(1)` como `"[object Number]"` y `Object.create(Date.prototype)` como `"[object Object]"`.
2. **Escapes `\u{...}` y límite `MAX_CAPTURES` en `RegExp`** (detectados por `diff@10.0.1` y `validator@13.15.35`): se añadió `read_unicode_escape_cp` para `\u{...}` en modo `u`/`v` dentro y fuera de clases de caracteres (reutilizando `ClassItem::SingleCp` para code points astrales) y se elevó el límite acotado `MAX_CAPTURES` de `32` a `128` (`crates/negu-builtins/src/regexp.rs`).
3. **Hoisting de `FunctionDecl` dentro de `StmtKind::Block`** (detectado por `diff@10.0.1` minificado: `buildSkeleton` invocado antes de su declaración al final del bloque `if`): se añadió el pase de hoisting al inicio de `StmtKind::Block` en `crates/negu-compiler/src/codegen.rs`, alineado con `emit_script_or_fn_body`.

## 4. Evidencia

Validación diferencial contra `quickjs-ng v0.19.0` (`benchmarks/results/stage3b-libraries/`):

- **`TZ=UTC`, T0 (`t0-utc.json`):** **50/50** coincidencias exactas (`qjs valid: 50/50`).
- **`TZ=UTC`, T1 (`t1-utc.json`):** **50/50** coincidencias exactas (`qjs valid: 50/50`).
- **Zona horaria local (`t1-local.json`):** **48/50** coincidencias (`qjs valid: 50/50`); las únicas 2 diferencias son `dayjs` y `fecha` porque `Date` en Negu opera deliberadamente en UTC-0 (`#![no_std]`) mientras `quickjs-ng` usa el huso horario del host.
- **Pruebas de regresión y passlists:** `semantics_regression` **40/40**, `conformance/nano_passlist.txt` **13 706/13 706** (`0` regresiones), `conformance/regression_passlist.txt` **29 506/29 506** (`0` regresiones).

Los 16 tarballs de descarte analizados durante el sondeo (paquetes ESM puros, con `require` múltiple o APIs de Node como `node:fs`/`crypto`/`worker_threads`) fueron eliminados de `tests/libraries/vendor/`.

## 5. Consecuencias

- **Mejora:** cobertura real de 50 bibliotecas de producción en 4 dominios sin polyfills, con tres bugs reales de runtime/RegExp/compilador corregidos y protegidos por regresión.
- **Límite conocido:** el corpus cubre CJS/UMD de archivo único; los paquetes ESM de varios archivos o dependientes de `Intl` completo/Node/DOM quedan fuera del alcance actual de `AC5`.
- **Mantenibilidad:** `tests/libraries/setup.py` verifica el SHA-256 de los 50 tarballs antes de extraer y `run_libraries.py --require-all-qjs --require-all-pass` sirve como puerta reproducible.
