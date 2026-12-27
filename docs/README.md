# Documentación

La referencia normativa es la especificación técnica v4.0 en la raíz del
proyecto. Las reglas operativas de desarrollo están en `AGENTS.md` (raíz).

## Guías

- `guia-metricas-fase-1.md` — explicación directa de las tres VMs, las seis
  cargas, las métricas técnicas (bytecode, despachos, LLVM, `%rsp`, frame,
  RSS) y los casos del estudio de referencias de heap.

## Decisiones de arquitectura

Toda decisión se registra como ADR en `docs/adr/` usando
`0000-plantilla.md`. Consultar `AGENTS.md` sección 4 para la disciplina
obligatoria y la lista de decisiones abiertas.

ADRs existentes:

- `0001-esqueleto-inicial.md` — workspace, edición de Rust y andamiaje
  provisional del pipeline.
- `0002-laboratorio-comparativo.md` — laboratorio comparativo reproducible
  (`negu-lab`) y referencias fijadas.
- `0003-dimension-bytecode-del-laboratorio.md` — doble dimensión fuente vs.
  bytecode precompilado y cargador `qjs-bcrun`.
- `0004-correcciones-metodologicas-del-laboratorio.md` — medición de RSS vía
  `rss-run` (cero dependencias y cero `unsafe` en Rust), paridad de banderas,
  `--memory-limit 64M` en MicroQuickJS, costes marginales sin truncado y
  validación cruzada estricta.
- `0005-representacion-compact64.md` — representación `Compact64` (NaN-boxing
  IEEE 754 en `u64`, cero `unsafe`), `ObjectHandle`/`StringHandle`/`SymbolId`
  y operaciones numéricas compartidas en `negu-runtime`.
- `0006-referencias-de-heap.md` — adopción de handles indexados
  (`handle_raw`, `4 B/obj`) tras estudio empírico frente a handles
  generacionales y punteros comprimidos (`heap-refs.rs`).
- `0007-isa-virtual-definitiva.md` — elección de la VM de acumulador
  (estilo V8 Ignition) como ISA virtual definitiva tras comparar pila,
  registros y acumulador en `negu-vm-bench`, `rss-run` y ensamblador LLVM.
- `0008-codificacion-strings-y-atomos.md` — codificación dual Latin-1 /
  UTF-16 plana (`JsString`) y `AtomTable` (`AtomId(u32)`) basada en
  `benchmarks/experiments/strings.rs`.
- `0009-heap-gc-mark-and-sweep.md` — heap sobre `handle_raw`, recolector
  Mark-and-Sweep preciso iterativo, `RootStack`, contrato OOM y política de
  evolución del GC.
- `0010-objetos-shapes-y-builtins-base.md` — `Shape` con transiciones y
  `INLINE_SLOTS = 4`, `ArrayStorage` (`UnboxedI32`/`Compact64`/`Sparse`) y
  builtins base de capa 1 en `negu-builtins`.
- `0011-formato-bytecode-nbc-y-verificador.md` — contenedor binario `.nbc`
  v1.0 (little-endian, CRC-64/XZ, prefijo `WIDE`), política de versionado y
  verificador estructural obligatorio (`VerifiedModule`).
- `0012-frontend-ecmascript-y-hir.md` — pipeline `Lexer → Parser/AST → HIR
  → Codegen (.nbc)` en `negu-compiler` con ES5 + núcleo ES6+, TDZ, análisis
  de captura y límite `MAX_PARSE_DEPTH = 64`.
- `0013-vm-closures-excepciones-y-host.md` — VM T0 sobre `VerifiedModule` con
  `CallFrame`s, closures (`UpvalueCell`), excepciones `try`/`catch`/`finally`,
  builtins de capa 1 invocables, `register_native` y CLI `run`/`build`/`inspect`.
- `0014-integracion-test262-y-linea-base-fase-3.md` — corredor
  `negu-test262`, suite diferencial fuente vs. `.nbc` (`phase3_conformance.rs`),
  habilitación de Negu en `negu-lab` y línea base de Fase 3.
- `0015-cierre-fase-3-test262-y-comparativa-4-motores.md` — cierre formal de
  Fase 3: caché `proto_roots` en `ShapeTable` (−87.3% RSS en `object-shapes`),
  `const`/`finally`, primera corrida real de `tc39/test262` (`3874/18316`,
  0 crashes) y comparativa completa de 4 motores en `negu-lab`.
- `0016-jobs-interrupciones-y-reentrada.md` — cola FIFO de jobs controlada por
  el host (`enqueue_job`/`poll_jobs`/`max_jobs`), cancelación asíncrona no
  capturable (`InterruptHandle`), límite `max_modules` y reentrada recursiva
  `JS -> host -> JS` segura frente al GC (`Rc<dyn Fn>` + `HostCallGuard`).
- `0017-abi-c-libnegu-y-versionado.md` — ABI C estable (`negu.h` / `libnegu`),
  SemVer ABI independiente (`1.0.0`), patrón baton sin UB para reentrada,
  afinidad de hilo, `catch_unwind`, `unsafe` aislado en `abi.rs` y arnés C11.
- `0018-cli-benchmark-perfiles-y-multi-instancia.md` — CLI completo (`run` con
  límites, `build --strip-debug`, `inspect`, `negu benchmark` con JSON),
  perfiles aditivos `release-size`/`release-fast`, matriz de tamaños y estudio
  multi-instancia (`empty`/`shared`/`separate`, `N=1..1000`).
- `0019-soporte-p0-y-distribucion.md` — soporte P0 (Linux, Windows MSVC,
  macOS), integración `pkg-config`/`CMake`, scripts de empaquetado con
  SHA-256, workflows `ci.yml`/`release.yml` y cierre de Fase 4.
- `0020-nivel-adaptativo-t1-y-ropes.md` — nivel adaptativo T1 (ICs laterales
  acotadas con `proto_epoch`, rutas rápidas `Int32`/arrays densos), ropes
  iterativos en `negu-gc` (`str_worklist` + `flatten_string`), llamadas sin
  clonado (`USES_ARGS`) y flag `--tier t0|t1`.
- `0021-conformidad-capa-1-y-descriptores.md` — constructores/callables reales
  (`Object`/`Array`/`String`/`Number`/`Boolean`), `PrimitiveWrapper`,
  `BoundFunction`, `ToPrimitive`, `get`/`set` (`op::DEF_METHOD`), descriptores
  (`defineProperty`/`freeze`/`seal`) con `ShapeTable::alloc_shape` y métodos
  de `Array`/`String`/`Math` `#![no_std]`.
- `0022-biblioteca-estandar-capa-2-y-ephemerons.md` — `Symbol`, `Map`, `Set`,
  `WeakMap`/`WeakSet` con ephemerons iterativos en `Heap::collect`, `BigInt`
  `#![no_std]` (`TAG_BIGINT`), `ArrayBuffer`/`DataView`/9 `TypedArray`,
  `Proxy`/`Reflect`, `RegExp` acotado contra ReDoS y `.nbc` v1.1 compatible
  con v1.0.
- `0023-promesas-generadores-modulos-e-intl.md` — `Promise` sobre la cola FIFO
  `VmContext.jobs`, `Generator`/`async`/`await` unificados
  (`ObjectKind::Generator`), `[Symbol.iterator]` en `for..of`, módulos ES con
  `SectionKind::Modules` en `.nbc` v1.2 (compatible con v1.0 y v1.1) y
  `ModuleLoader` explícito, más feature aditiva `intl` desactivada por defecto
  (`#![no_std]`, tablas mínimas integradas, cero dependencias).
- `0024-abi-c-1-1-y-sdks-cpp-python.md` — evolución retrocompatible de la
  ABI C (`1.0.0 -> 1.1.0`): `NEGU_VAL_BIGINT = 7`, `execution_tier` e
  `ic_budget_bytes` en `NeguEngineConfig` con lectura sin UB para llamadores
  v1.0 (`NeguEngineConfigV10`), `negu_has_intl`, SDK oficial C++17 header-only
  RAII (`sdk/cpp/`) y SDK oficial Python 3 `ctypes` (`sdk/python/`).
- `0025-cierre-fase-5-test262-y-comparativa-t1.md` — cierre formal de Fase 5:
  soporte `flags: [async]`/`$DONE` en `negu-test262`, corrección de marcos
  huérfanos en `resume_generator_raw`/`invoke_callback`, Test262 ampliado
  (`6823` en 17 dirs base, `7480` en 30 dirs, `0 crashed`), comparativa T0 vs.
  T1 (`1.30×–1.68×`) y corrida de 4 motores en `negu-lab`.
- `0026-compatibilidad-windows-macos-negu-lab.md` — pruebas POSIX de
  `negu-lab` acotadas con `#[cfg(unix)]` para `cargo test --workspace` en
  Windows y `_DARWIN_C_SOURCE` en `rss-run.c` para exponer `wait4()` en macOS.
- `0027-compresion-objectkind-bucle-t1-y-nbc-zero-copy.md` — compresión de
  `ObjectKind` a `16 B` (`Box` en variantes pesadas), `OBJECT_HEADER_BYTES`
  real, restauración de opcodes calientes e IC inline con `reload_frame`
  condicional en T1, vista `CODE` zero-copy sobre `Arc<[u8]>`
  (`Engine::load_nbc_arc`) y nota T1 en `negu-lab`.
- `0028-completitud-lenguaje-y-stdlib-fase-5.md` — `eval`/`new Function` con
  `EvalCompiler` inyectado, clases con `#privados` y `static {}`,
  `WeakRef`/`FinalizationRegistry`, `SharedArrayBuffer`/`Atomics` sin `unsafe`,
  `async function*`/`for await..of`, `RegExp` extendido y propagación de
  excepciones JS desde callbacks nativos.
- `0029-conformidad-test262-y-modulos-en-corredor.md` — corrección de
  `InvalidRegisterIndex` (`argc == 0` en `new`), lectura de `.name`/`.message`
  en `unwind`, `length`/`name` en funciones, `Boolean.prototype` envoltorio,
  `Object.prototype.toString` con `[Symbol.toStringTag]`, `toLocaleString`,
  `toFixed`/`toPrecision`/`toExponential`, `defineProperty` parcial y
  `Test262ModuleLoader` con `flags: [module]`.
- `0030-sdk-go-observabilidad-y-fuzzing.md` — SDK oficial de Go (`cgo`) sobre
  `negu.h` v1.1.0, observabilidad GC/VM (`GcCycleStats`, `HeapDiagnostics`,
  `Heap::set_gc_hook`, `Observer`, `--trace-gc`/`--profile-json`), paquete
  aislado `fuzz/` con `fuzz_smoke.rs` y trabajos `verify-go-sdk`/`verify-miri`
  en CI.
- `0031-cierre-deudas-fases-1-5.md` — cierre definitivo de deudas de Fases 1
  a 5: Test262 (`10366` en 17 dirs base, `11151` en 30 dirs, `0 crashed`),
  T0 vs. T1 (`1.25×–1.92×`), `negu-lab` de 4 motores (`object-shapes`
  `21.26 MiB`), matriz de tamaños y auditoría final.
- `0032-contrato-runtime-aot-y-mir.md` — contrato seguro `VM ↔ AOT` en
  `crates/negu-vm/src/aot.rs`, workspace aislado `backends/negu-aot/`,
  lowering MIR/CFG común (`negu-aot-mir`) y runtime estático `negu-aot-rt`
  con `AotFrame` en pila nativa.
- `0033-prototipos-aot-cranelift-y-llvm.md` — prototipos AOT duales
  Cranelift `0.138.2` (feature `cranelift`) y LLVM IR textual (`.ll` +
  `clang`, 0 deps Rust), fast paths seguros en `negu-vm/src/aot.rs` y suite
  diferencial `T0 == Cranelift == LLVM` (8/8 cargas + 6/6 casos borde).
- `0034-decision-backend-aot-cranelift-vs-llvm.md` — optimizaciones AOT
  (`base_proto_epoch`, unarias inline y `GlobalIcSlot`), comparativa empírica
  completa (`aot-compare.sh`), elección de LLVM (`clang -x ir`) como backend
  por defecto manteniendo `--backend cranelift` opt-in y cierre de la última
  decisión abierta de `AGENTS.md` §4.
- `0035-cierre-fase-6-aot-y-comparativa.md` — integración CLI
  `negu build --target native` delegando al binario acompañante `negu-aot`,
  trabajo opcional `verify-aot` en CI, comparativa unificada `T1 @nbc` vs.
  AOT vs. motores de `ADR-0031` y cierre formal de Fase 6.
- [ADR-0036](adr/0036-perfiles-aditivos.md) — perfiles aditivos y contexto de ejecución.
- [ADR-0037](adr/0037-laboratorio-perfiles.md) — mediciones por perfil y nivel.
- [ADR-0038](adr/0038-capacidades-nano.md) — validación de bytecode externo para Nano.
- [ADR-0039](adr/0039-depuracion-full.md) — inspección síncrona desde el host.
- [ADR-0040](adr/0040-prototipos-opcionales-nano.md) — prototipos de capa 2 opcionales en Nano.
- [ADR-0041](adr/0041-despacho-nano.md) — despacho especializado de Nano y control de símbolos.
- [ADR-0042](adr/0042-tablas-fijas-nano.md) — preasignación opcional de tablas en Nano.
- [ADR-0043](adr/0043-seguridad-pila-nativa-y-reentrada-generadores.md) — rechazo de reentrada en generadores activos (`TypeError`), eliminación de clonado de `GeneratorData` y guarda `max_native_depth` en `1–2 MiB`.
- [ADR-0044](adr/0044-correcciones-semantica-closures-arrow-labels-delete.md) — análisis `hir` por span, entornos por iteración en `for (let)`, `this` léxico y rechazo de `new` en arrows, etiquetas `break`/`continue`, `arguments`/`...rest`, TDZ de bloque, expresiones nombradas, `delete` con slot libre en diccionario, `Object.create(null)`, `Function.prototype.apply` y `String(undefined)`.
- [ADR-0045](adr/0045-builtins-esenciales-super-clases-error-y-stack.md) — `Number.prototype.toString(radix)`, expansión `$1`/`$&`/`$$`/`` $` ``/`$'`/`$<name>` en `replace`/`replaceAll`, grupos y `limit` en `split`, `JSON.stringify` completo, `super`/herencia estática, subclases de `Error` y `error.stack`.
- [ADR-0046](adr/0046-sintaxis-es2020-date-nostd-y-microtasks-cli.md) — optional chaining `?.`, asignación destructuring, tagged templates, `Date` `#![no_std]` con reloj inyectado por el host (`ModernIntrinsics` + `PrimitiveWrapper`) y drenado de `poll_jobs` en `negu run`.
- [ADR-0047](adr/0047-validacion-diferencial-qjs-ratchet-test262-y-conformidad.md) — corpus diferencial byte a byte contra `quickjs-ng v0.19.0` (`44/44`, CI `verify-differential-qjs`), ratchet Test262 (`432/432`), nueva línea base (`12 770` base / `14 578` ampliada, `0 crashed`) y auditoría honesta de conformidad y rendimiento.
- [ADR-0048](adr/0048-shapes-diccionario-seguridad-embebible-y-rangeerror.md) — shapes diccionario *in-place* (`next_slot`/`free_slots`/`dict_index`), blindaje iterativo de `join`/`flat`/`.bind()`/AST/`hir`/`codegen` y `RangeError` atrapable incl. `Proxy` y `async function*`.
- [ADR-0049](adr/0049-toprimitive-numericos-iterables-json-y-campos-clase.md) — `ToPrimitive` completo (`Date[Symbol.toPrimitive]`), `parse_js_string_number` (`0x`/`0b`/`0o`), iterables en `arguments`/spread/`Array.prototype.{values,keys,entries,flatMap}`, getters/`Proxy` en JSON + `reviver` y captura de `this` en campos de clase.
- [ADR-0050](adr/0050-modo-estricto-metadatos-constructores-y-conformidad.md) — `alloc_native_fn` (`.name`/`.length`), `EvalError`/`URIError` y herencia de constructores `Error`, `Function.prototype.toString`, receptores estrictos y cumplimiento de `'use strict'` en VM/compilador/AOT.
- [ADR-0051](adr/0051-blindaje-conformidad-ratchet-completo-y-medicion.md) — `RangeError` atrapable en AOT, fix de desenrollado en `DEL_PROP`/`DEL_ELEM`, corpus diferencial 3 vías (`54` casos, diff `0 B`), ratchet completo Test262 (`15 615/15 615` en `10.86 s`), 8 000 `var` en `0.03 s` y re-medición `negu-lab`.
- [ADR-0052](adr/0052-cargas-richards-y-deltablue-en-laboratorio.md) — integración standalone de `richards.js` (BSD-3-Clause) y `deltablue.js` (GPL-2.0-or-later, aislada en `benchmarks/workloads/`) en `negu-lab` (`80/80` series, validación cruzada `10/10` y nueva línea base OO).
- [ADR-0053](adr/0053-alcance-var-desestructuracion-rest-y-registros.md) — alcance de `var` en bloques/`for`/`catch` (Annex B.3.5)/`static {}`, predeclaración de patrones sin clobbering, opcodes `COPY_DATA_PROPS`/`CHECK_OBJ_COERCIBLE`/`TO_PROP_KEY`, `Object.assign`/`slow_get_elem`, Octane sin `NaN`, diferencial 3 vías (`57` casos) y Test262 (`14 551` base / `16 409` ampliada).
- [ADR-0054](adr/0054-consolidacion-y-formalizacion-de-perfiles.md) — contratos de perfiles, presupuestos de Nano, mapas externos y locales en Full.
- [ADR-0055](adr/0055-optimizacion-bucle-caliente-t1-e-ics-inline.md) — bucle T1, invalidación de IC y medición de diez cargas.
- [ADR-0056](adr/0056-conformidad-fase5-object-error-typedarray-y-cobertura-por-perfil.md) — descriptores, errores, secuencias y cobertura Test262 por perfil.
- [ADR-0057](adr/0057-blindaje-raices-gc-y-auditoria-gc-zeal.md) — blindaje integral de raíces GC (`CombinedRoots`, `AllocRoots`, `ContextRoots`/`VmRoots` completos) y auditoría determinista `gc_zeal` con cuarentena anti-ABA.
- [ADR-0058](adr/0058-conformidad-fase5-objetos-destructuring-promise-regexp-set.md) — métodos de objeto, patrones, Promise, RegExp, Set y cobertura por perfil.
- [ADR-0059](adr/0059-superinstrucciones-t1-y-laboratorio-completo-s21.md) — inmediatos, saltos fusionados y [laboratorio](laboratorio-0059.md).
- [ADR-0060](adr/0060-contrato-desoptimizacion-safepoints-y-puerta-fase-7.md) — ámbitos por PC, memoria indirecta y reanudación T0 con GC.
