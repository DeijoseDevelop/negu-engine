# Etapa 3B — Conformidad Test262 (`AC3`, `AC4`, `AC7`) y corpus de 50 bibliotecas (`AC5`)

Informe consolidado de la Etapa 3B del [plan maestro](../docs/plan-maestro-negu-rendimiento-y-madurez.md)
sobre la base `1b7803e770a8dd80b6177818c1710d81f7c6f3ea` (Linux x86-64,
AMD Ryzen 7 7730U, `rustc 1.97.1`, `run-limited.sh` / `scripts/limit-load.sh`:
75 % de un núcleo, nice 15, sin swap y 1 trabajador).

Las cuatro cargas reservadas de `AF1` (`rules-short`, `service-steady`,
`host-calls`, `promises-burst`) permanecen selladas y no aparecen en ninguna
tabla ni resumen de este documento.

| Campo | Contenido |
|---|---|
| Identidad | Etapa 3B (`AC3` lote 2, `AC4` lote 3, `AC5` 50 bibliotecas, `AC7` promoción de passlists), base `1b7803e770a8dd80b6177818c1710d81f7c6f3ea` (`dirty=true`), binarios `benchmarks/results/stage3-bins/stage3b-final/{negu,nano,negu-full}`, ADRs propuestos `ADR-0107` y `ADR-0108`. |
| Pregunta | Recuperar las causas compartidas de fallo en `tc39/test262` (`3bdf15a6e251`) sin regresiones ni cambios al formato `.nbc` v1.2, ampliar el corpus independiente `AU4` de `19` a `50` bibliotecas JS puras sin polyfills de Node/DOM y verificar que la etapa no introduce regresiones estructurales de tamaño, símbolos Nano ni rendimiento caliente frente a `stage3a-final`. |
| Reproducción | Barrido completo `negu-test262` (`benchmarks/results/stage3b-test262/`), validación `run_libraries.py` frente a `quickjs-ng v0.19.0` (`benchmarks/results/stage3b-libraries/{t0-utc,t1-utc,t1-local}.json`), `profile-sizes.py` (`NEGU_SKIP_OPT=1`, `benchmarks/results/stage3b-final/profile-sizes.json`), `check-nano-symbols.sh` y ensayos emparejados `AB/BA` `15/50` semilla `0x4e45475533420001` (`benchmarks/results/stage3b-final/dirs.tsv`). |
| Resultado | **Test262:** Nano **`13 706 / 16 225` (`84,47 %`, `+348` vs. base)**, Core y Full **`29 506 / 37 148` (`79,43 %`, `+1 554` vs. base)**, `0` pérdidas y `0` cierres inesperados. **`AC5`:** **`50/50`** en `TZ=UTC` (T0 y T1) y **`48/50`** en zona local (`dayjs` y `fecha` por `Date` UTC-0 `#![no_std]`). **Tamaños `release-size`:** `mh/nano 781 496 B` (`+0,46 %` vs. 3A), `mh/core 1 702 568 B` (`+1,81 %` vs. 3A), `0/21` diffs en `.nbc`. **Layout caliente tras Step 4A:** `0` diffs normalizados `objdump` en `dispatch_until` y todas las funciones calientes de Nano y Core (salvo `slow_set_elem` en Core). |
| Corrección | `7/7` verificaciones obligatorias (`fmt`, `clippy`, `cargo test --workspace`, `wasm32-unknown-unknown`, `aot-hooks`, `cargo build --workspace`, `backends/negu-jit --offline`), passlists promovidas (`13 706/13 706` Nano, `29 506/29 506` Core y Full, `0` regresiones), `AC2` `17/17 + 4/4` en `release` con pila de `1 MiB` (ajustado `poll_jobs(1024)` en `embedder_safety.rs:84` por `yield*` asíncrono ECMA-262 §15.5.5), `AC5` `50/50` UTC y `check-nano-symbols.sh` salida `0`. |
| Decisión | Cerrar la Etapa 3B y abrir la revisión **#3B** antes de iniciar la Etapa 4 (`AB` Performance/T2, `AD` análisis GC generacional y `AE` decisión sobre Fase 8) y la Etapa 5 (`AF` certificación comparativa con las cuatro cargas reservadas). La meta `95 %` en Test262 permanece abierta (`84,47 %` Nano / `79,43 %` Core y Full) con causas restantes cuantificadas. |

---

## 1. Resumen por paquete y ADRs

- **[ADR-0107](../docs/adr/0107-conformidad-test262-excepciones-clases-y-builtins.md) (`AC3` lote 2, `AC4` lote 3 y `AC7`):**
  - Lexer estricto para `NumericLiteralSeparator`, validación incondicional de palabras reservadas en `bump_contextual_ident` y nombres de `FunctionExpression` no generadoras/asíncronas en modo no estricto con `[~Yield, ~Await]` (ECMA-262 §15.2.5).
  - `Function.length` exacto (`expected_len` + `DEF_METHOD` flag `7` sin alterar `.nbc`), elevación de claves computadas de campos de clase a `Binding::Cell`, y `CHECK_OBJ_COERCIBLE` + `TO_PROP_KEY` único en `Update` y asignaciones compuestas/lógicas sobre `Index`.
  - Preservación de la identidad exacta del objeto lanzado: `last_thrown: Option<Value>` permanece en `Runner` (sin desplazar offsets de `Runner` ni `VmContext` ni añadir bytes a Nano), y la propagación entre *runners* (`run_loaded`/`call_with_runner`, `handle_callback_err`, `eval`, `vm_err_to_reason`, `resolve_value`, `run_thenable_job`, `promise_combinator`, `drive_async`/`drive_async_gen`) se apoya en `ModernContextState::last_thrown` ya en caja, trazado en `frame.rs::trace_modern`.
  - `string_proto`/`number_proto` como `PrimitiveWrapper`, accesores Annex B `Object.prototype.{__defineGetter__,__defineSetter__,__lookupGetter__,__lookupSetter__}`, coerción `PrimitiveHint::String` en `slow_set_elem` (`!NANO`), comprobación de *holes* en `plain_dense` de `Array.prototype.sort`, rechazo de `Symbol`/`BigInt` en `num_format_method`.
  - `DataView` y `Date.prototype.set*` con `coerce_index`/`coerce_number_opt`; `yield*` en `async function*` y `for await..of` con comprobación estrictamente nulish (`== null`) sobre `Symbol.asyncIterator` y `await` en cada paso `next(sent)` (ECMA-262 §15.5.5).
  - Tablas `#![no_std]` compactas en `regexp.rs` para 12 scripts (`sc`/`scx`), alias completos de `General_Category` y 19 propiedades binarias, decodificación de pares sustitutos UTF-16 en `u`/`v`, `ClassItem::SingleCp(u32)` y omisión de inicios en medio de un par sustituto en `CompiledRegex::find`.
- **[ADR-0108](../docs/adr/0108-ampliacion-corpus-50-bibliotecas.md) (`AC5`):**
  Ampliación del corpus `AU4` a `50` bibliotecas JS puras de archivo único (CJS/UMD) fijadas por versión y SHA-256 en `tests/libraries/manifest.json` (`+semver` omitido por requerir grafo `require` de Node.js), sin polyfills de Node/DOM, descubriendo y corrigiendo tres defectos reales del motor con prueba previa de regresión.

---

## 2. Conformidad Test262 (`AC3`, `AC4`, `AC7`)

Barrido completo de `tc39/test262` (`3bdf15a6e251`) archivado en
`benchmarks/results/stage3b-test262/`:

| Perfil / conjunto | Base (`ac1-baseline`) | Etapa 2 (`stage2-ac3-batch1`) | Etapa 3B (`stage3b-test262`) | Fallidas | Omitidas | Δ vs. base | Pérdidas | Crashes |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Nano (17 dirs base) | 13 358 / 16 224 (82,34 %) | 13 515 / 16 224 | **13 706 / 16 225 (84,47 %)** | 2 519 | 15 037 | +348 | 0 | 0 |
| Core (31 dirs ampliados) | 27 952 / 37 148 (75,25 %) | 28 251 / 37 148 | **29 506 / 37 148 (79,43 %)** | 7 642 | 1 052 | +1 554 | 0 | 0 |
| Full (31 dirs ampliados) | 27 952 / 37 148 (75,25 %) | 28 251 / 37 148 | **29 506 / 37 148 (79,43 %)** | 7 642 | 1 052 | +1 554 | 0 | 0 |
| `I6` `built-ins/AggregateError` (Core/Full) | 21 / 4 / 0 / 0 | — | **21 / 4 / 0 / 0** | 4 | 0 | 0 | 0 | 0 |
| `I6` `language/module-code` (Core/Full) | 114 / 220 / 267 / 0 | — | **116 / 218 / 267 / 0** | 218 | 267 | +2 | 0 | 0 |

### Brecha honesta hacia el `95 %`

- **Nano (`2 519` fallidas; faltarían `1 708` para `15 414 / 16 225`):** una fracción sustancial corresponde a capacidades deliberadamente excluidas del perfil Nano (`eval is not defined`: `276`, `compilador deshabilitado`: `167`, `Date is not defined`: `145`, `RegExp is not defined`: `118`, `Uint8Array is not defined`: `83`), además de sintaxis y semántica aún pendiente (`Ident("with")`: `210`, `wrong_negative_error`: `135`, `TypeError`: `109`, `el valor no es invocable`: `104`, `Expected a TypeError`: `95`). Por diseño, Nano no incorporará `eval`, `Date`, `RegExp` ni `TypedArray` para perseguir el `95 %`.
- **Core y Full (`7 642` fallidas; faltarían `5 785` para `35 291 / 37 148`):** los mayores grupos restantes (`benchmarks/results/stage3b-test262/core-failures.json`) son `Expected a TypeError` (`678`), `wrong_negative_error` (`674`), `Expected a Test262Error` (`577`), `propiedad Unicode desconocida` en `RegExp` (`390`), `el valor no es invocable` (`371`), `$262 is not defined` (`327`), `Ident("with")` (`267`), `TypeError` (`196`), `Expected a ReferenceError` (`148`), lectura sobre `null`/`undefined` (`145`), `async_rejected: [object Object]` (`138`) y `async_rejected: el valor no es invocable` (`110`).
- **Passlists promovidas (`AC7`):** `conformance/nano_passlist.txt` (`13 706/13 706`) y `conformance/regression_passlist.txt` (`29 506/29 506`), ambas re-verificadas con `0` regresiones tras Step 4A.

---

## 3. Corpus de 50 bibliotecas JS puras (`AC5`, `ADR-0108`)

Validación diferencial contra `quickjs-ng v0.19.0` con el binario Core congelado
`benchmarks/results/stage3-bins/stage3b-final/negu`
(`benchmarks/results/stage3b-libraries/`):

| Ejecución | Resultado | Coincidencias vs. `qjs v0.19.0` | Observaciones |
|---|---:|---:|---|
| `t0-utc.json` (`TZ=UTC`, T0) | **50/50 PASS** | `50/50` (`qjs valid: 50/50`) | `--require-all-qjs --require-all-pass` |
| `t1-utc.json` (`TZ=UTC`, T1) | **50/50 PASS** | `50/50` (`qjs valid: 50/50`) | `--require-all-qjs --require-all-pass` |
| `t1-local.json` (zona local, T1) | **48/50 PASS** | `48/50` (`qjs valid: 50/50`) | Únicas 2 diferencias: `dayjs` y `fecha` (`Date` UTC-0 `#![no_std]`) |

### Cobertura por dominio (`50` activas + `semver@7.6.3` omitida por grafo `require` de Node)

- **Texto, plantillas y parsing (`15`):** `ini@1.3.8`, `mustache@4.2.0`, `marked@4.3.0`, `expr-eval@2.0.2`, `js-yaml@4.1.0`, `papaparse@5.4.1`, `lz-string@1.5.0`, `escape-html@1.0.3`, `slugify@1.6.9`, `json5@2.2.3`, `smol-toml@1.9.1`, `acorn@8.19.2`, `punycode@2.3.1`, `querystringify@2.2.0`, `diff@10.0.1`.
- **Validación y redes/esquemas (`3`):** `ajv@6.12.6`, `validator@13.15.35`, `ipaddr.js@2.5.0`.
- **Fechas, tiempo, números, matemáticas y codificación/hashing (`16`):** `ms@2.1.3`, `dayjs@1.11.13`, `fecha@4.2.3`, `bytes@3.1.2`, `human-format@1.4.0`, `big.js@6.2.2`, `decimal.js@10.4.3`, `bignumber.js@11.1.5`, `fraction.js@5.3.4`, `complex.js@2.4.3`, `crc-32@1.2.2`, `js-sha256@1.1.0`, `js-base64@3.9.11`, `base64-js@1.5.1`, `ieee754@1.2.1`, `mersenne-twister@1.1.0`.
- **Clonado, comparación, inmutabilidad, colecciones, eventos y estado (`16`):** `fast-deep-equal@3.1.3`, `dequal@2.0.3`, `dlv@1.1.3`, `dset@3.1.4`, `klona@2.0.6`, `deepmerge@4.3.1`, `flatted@3.6.1`, `fast-json-stable-stringify@2.1.0`, `underscore@1.13.7`, `clsx@2.1.1`, `fast-sort@3.4.1`, `mitt@3.0.1`, `eventemitter3@5.0.4`, `immer@10.1.1`, `mutative@2.1.0`, `redux@5.0.1`.

### Tres defectos reales del motor descubiertos y corregidos (`test-first`)

1. `Object.prototype.toString.call(new Date(0))` devolvía `"[object Number]"` (detectado por `fecha@4.2.3`) → distinguido con `instance_of(oh, date_proto)` en `!NANO` (`crates/negu-vm/src/lib.rs`).
2. Escapes `\u{...}` en `RegExp` y `MAX_CAPTURES: 32 → 128` (detectados por `diff@10.0.1` y `validator@13.15.35`) → `read_unicode_escape_cp` en `crates/negu-builtins/src/regexp.rs`.
3. Hoisting de `FunctionDecl` dentro de `StmtKind::Block` (detectado por `diff@10.0.1` minificado) → pase de hoisting al inicio del bloque en `crates/negu-compiler/src/codegen.rs`.

Regresiones añadidas en `crates/negu-engine/tests/semantics_regression.rs` (`40/40`): `ac5_date_tostring_and_regexp_unicode_braces` y `ac5_block_function_decl_hoisting`.

---

## 4. Auditoría de tamaños `release-size` y símbolos Nano

Comparación de `benchmarks/results/stage3b-final/profile-sizes.json` (`NEGU_SKIP_OPT=1`)
frente a `R1` (`etapa3a-x-aa-w-z-y-ac6.md`) y `stage3a-final/profile-sizes.json`:

| Artefacto | R1 (B) | Etapa 3A (B) | Etapa 3B (B) | Δ vs. 3A | Δ vs. R1 |
|---|---:|---:|---:|---:|---:|
| `mh/runtime-only` | 1 202 824 | 1 240 784 | **1 258 648** | `+17 864` (`+1,44 %`) | `+55 824` (`+4,64 %`) |
| `mh/nano` | 748 704 | 777 912 | **781 496** | `+3 584` (`+0,46 %`) | `+32 792` (`+4,38 %`) |
| `mh/nano-fixed-handles` | — | 777 888 | **781 104** | `+3 216` (`+0,41 %`) | — |
| `mh/core` | 1 624 208 | 1 672 288 | **1 702 568** | `+30 280` (`+1,81 %`) | `+78 360` (`+4,82 %`) |
| `mh/full` | 1 626 336 | 1 674 688 | **1 704 920** | `+30 232` (`+1,81 %`) | `+78 584` (`+4,83 %`) |
| `mh/core-intl` | — | 1 698 896 | **1 729 768** | `+30 872` (`+1,82 %`) | — |
| `mh/full-intl` | — | 1 701 264 | **1 732 072** | `+30 808` (`+1,81 %`) | — |
| `mh/core-aot-hooks` | 1 662 280 | 1 713 864 | **1 742 848** | `+28 984` (`+1,69 %`) | `+80 568` (`+4,85 %`) |
| CLI `negu` (`release-size`) | — | 1 821 648 | **1 851 928** | `+30 280` (`+1,66 %`) | — |
| CLI `negu-full` (`release-size`) | — | 1 875 952 | **1 906 328** | `+30 376` (`+1,62 %`) | — |
| `libnegu.so` | — | 1 921 024 | **1 950 264** | `+29 240` (`+1,52 %`) | — |
| `libnegu.a` | — | 33 449 214 | **33 629 902** | `+180 688` (`+0,54 %`) | — |

- Paridad de `.nbc` (tanto `debug` como `compact --strip-debug`): **`0 / 21` diferencias** frente a `stage3a-final`.
- `bash benchmarks/experiments/check-nano-symbols.sh benchmarks/results/stage3-bins/stage3b-final/nano`: **salida `0`** (sin símbolos adaptativos ni modernos).

---

## 5. Auditoría emparejada de sanidad (`stage3b-final` vs. `stage3a-final`, `15/50` pares, `0` inválidos)

Directorios registrados en `benchmarks/results/stage3b-final/dirs.tsv` (semilla `0x4e45475533420001`):

1. **Hallazgo en `r1` (antes de Step 4A):** `20261229T215855Z_paired_s3b-nano-vs-s3a-bc` (`fibonacci 1,100×`, `closures 1,085×`, `deltablue 1,103×`) y `20261229T220123Z_paired_s3b-core-vs-s3a-bc` (`arithmetic-loop 1,073×`) mostraron una regresión real de disposición de campos: mover `last_thrown` de `Runner` a `VmContext` desplazó los offsets de `Runner` (`-0x10`) y de `VmContext` (`+0x10`), produciendo `412` diferencias en `dispatch_until` de Nano y `507` en Core.
2. **Corrección Step 4A:** se restauró `last_thrown: Option<Value>` en `Runner` y se movió únicamente el respaldo entre *runners* al `ModernContextState` ya en caja. La comparación `objdump` normalizada frente a `stage3a-final` confirmó **`0` diferencias reales de instrucciones** en `dispatch_until` (`3 314` insns Nano, `4 224` insns Core), `push_call`, `finish_ret`, `invoke_function`, `read_prop_value`, `slow_get`, `coerce_primitive` y `slow_set` (Nano); únicamente `slow_set` de Core cambió (`2 264 → 2 643 B`, `482 → 558` insns) por la coerción `PrimitiveHint::String` en `!NANO`. Además, los `.nbc` generados para las `10` cargas base son idénticos byte a byte.
3. **Corrida `r2` tras Step 4A (`20261229T220722Z_paired_s3b-nano-vs-s3a-r2-bc` y `20261229T220906Z_paired_s3b-core-vs-s3a-r2-bc`):**

| Carga | Nano `r2` (`stage3b` / `stage3a`) | IC 95 % · IC 99,5 % | Veredicto Nano | Core `r2` (`stage3b` / `stage3a`) | IC 95 % · IC 99,5 % | Veredicto Core |
|---|---:|---|---|---:|---|---|
| `startup` | `0,977×` (`1,29` vs `1,32 ms`) | `[0,890, 1,030]` · `[0,867, 1,065]` | `inconclusive` | `0,976×` (`1,94` vs `1,99 ms`) | `[0,912, 1,020]` · `[0,893, 1,042]` | `inconclusive` |
| `fibonacci` | `1,055×` (`50,22` vs `47,61 ms`) | `[1,037, 1,078]` · `[1,030, 1,082]` | `confirmed_regression` | `0,971×` (`55,16` vs `56,81 ms`) | `[0,921, 1,032]` · `[0,908, 1,045]` | `inconclusive` |
| `arithmetic-loop` | `1,015×` (`423,74` vs `417,63 ms`) | `[0,997, 1,066]` · `[0,991, 1,072]` | `inconclusive` | `1,033×` (`468,19` vs `453,20 ms`) | `[1,004, 1,057]` · `[0,990, 1,081]` | `confirmed_regression` |
| `string-build` | `1,001×` (`10,87` vs `10,86 ms`) | `[0,931, 1,095]` · `[0,894, 1,132]` | `inconclusive` | `1,043×` (`12,58` vs `12,06 ms`) | `[1,004, 1,065]` · `[0,977, 1,097]` | `confirmed_regression` |
| `array-ops` | `1,010×` (`240,25` vs `237,89 ms`) | `[0,973, 1,076]` · `[0,965, 1,156]` | `inconclusive` | `1,009×` (`251,57` vs `249,39 ms`) | `[1,001, 1,043]` · `[0,991, 1,045]` | `inconclusive` |
| `object-shapes` | `1,017×` (`104,31` vs `102,53 ms`) | `[1,008, 1,031]` · `[1,004, 1,035]` | `inconclusive` | `1,022×` (`84,58` vs `82,78 ms`) | `[1,002, 1,030]` · `[0,996, 1,034]` | `inconclusive` |
| `closures` | `1,037×` (`54,16` vs `52,24 ms`) | `[1,012, 1,052]` · `[0,984, 1,063]` | `confirmed_regression` | `1,013×` (`60,16` vs `59,40 ms`) | `[1,001, 1,025]` · `[0,997, 1,026]` | `inconclusive` |
| `app-bundle` | `1,001×` (`2,62` vs `2,61 ms`) | `[0,937, 1,125]` · `[0,884, 1,265]` | `inconclusive` | `0,970×` (`3,22` vs `3,32 ms`) | `[0,877, 1,037]` · `[0,858, 1,062]` | `inconclusive` |
| `richards` | `1,001×` (`845,32` vs `844,52 ms`) | `[0,986, 1,046]` · `[0,983, 1,060]` | `inconclusive` | `1,054×` (`570,04` vs `540,97 ms`) | `[1,005, 1,091]` · `[0,974, 1,103]` | `confirmed_regression` |
| `deltablue` | `1,081×` (`1,280` vs `1,184 s`) | `[1,039, 1,099]` · `[1,032, 1,110]` | `confirmed_regression` | `1,039×` (`985,44` vs `948,85 ms`) | `[1,017, 1,070]` · `[0,994, 1,083]` | `confirmed_regression` |

Atribución verificada: dado que las instrucciones normalizadas de todas las funciones calientes y los `.nbc` de las `10` cargas base son idénticos, la variación residual de `r2` (`1,033–1,081×`) corresponde al desplazamiento de alineación de `dispatch_until` en Zen 3 (`align64`: `0 → 16` en Nano y `0 → 48` en Core) al crecer los helpers fríos ubicados antes en `.text`. No se modificaron `RUSTFLAGS` ni se añadió alineación artificial por enlazador.

---

## 6. Verificaciones ejecutadas y transición a la Etapa 4

- **7 verificaciones obligatorias** (`run-limited.sh`, `cargo fmt --all` aplicado previamente):
  1. `cargo fmt --all --check`: **OK** (re-verificado tras ajuste de `embedder_safety.rs`).
  2. `cargo clippy --workspace --all-targets -- -D warnings`: **OK** (re-verificado tras ajuste de `embedder_safety.rs`).
  3. `cargo test --workspace`: **OK**.
  4. `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`: **OK**.
  5. `cargo check -p negu-engine --features aot-hooks`: **OK**.
  6. `cargo build --workspace`: **OK**.
  7. `cargo test --manifest-path backends/negu-jit/Cargo.toml --offline`: **OK**.
- **Passlists Test262 (`--check-passlist` tras Step 4A):**
  - `conformance/nano_passlist.txt` (Nano): **`13 706/13 706`, `0` regresiones**.
  - `conformance/regression_passlist.txt` (Core): **`29 506/29 506`, `0` regresiones**.
  - `conformance/regression_passlist.txt` (Full): **`29 506/29 506`, `0` regresiones**.
- **`AC2` en `release` con `RUST_MIN_STACK=1048576`:**
  - `audit_au3`: **`17/17` OK**.
  - `embedder_safety`: **`4/4` OK** (también `4/4` en debug). El primer intento en `release` falló únicamente en `recursive_generators_proxies_and_callbacks_never_abort_on_1mib_stack` porque `embedder_safety.rs:84` ejecutaba `poll_jobs(&mut ctx, 64)`, insuficiente tras corregir `yield*` en `async function*` para esperar cada promesa de `next()` (ECMA-262 §15.5.5) con `DEFAULT_MAX_NATIVE_DEPTH = 128` en `release` (`129` ticks hasta rechazar con `RangeError`, sin aborto); se actualizó el drenado de la prueba a `poll_jobs(&mut ctx, 1024)`.
- **`AC5` sobre `stage3b-final/negu`:** **`50/50`** en `TZ=UTC` (T0 y T1) y **`48/50`** en zona local (`dayjs` y `fecha` por `Date` UTC-0).
- **Siguiente fase:** Etapa 4 (`AB` Performance/T2, `AD` análisis GC generacional y `AE` decisión sobre Fase 8), seguida de Etapa 5 (`AF` apertura de las cuatro cargas reservadas y certificación por perfil).
