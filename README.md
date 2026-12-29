<div align="center">

<img src="docs/assets/pako-hero.png" alt="Pako, mascota oficial de Negu Engine" width="200" />

# Negu Engine

**Motor ECMAScript modular, verificable y embebible escrito en Rust**

*Efficiency by architecture — Modular, Embeddable, Portable*

[![CI](https://github.com/DeijoseDevelop/negu-engine/actions/workflows/ci.yml/badge.svg)](https://github.com/DeijoseDevelop/negu-engine/actions/workflows/ci.yml)
![Versión](https://img.shields.io/badge/versión-0.1.0-c87a3b)
![Rust](https://img.shields.io/badge/Rust-edition_2024-000000?logo=rust)
![Dependencias](https://img.shields.io/badge/dependencias-0-2e7d32)
![Core](https://img.shields.io/badge/núcleo-no__std_%2B_alloc-1565c0)
![ABI C](https://img.shields.io/badge/ABI_C-1.2.0-546e7a)
![Licencia](https://img.shields.io/badge/licencia-MIT-blue)

[Inicio rápido](#inicio-rápido) · [Arquitectura](#arquitectura) · [Embebido y SDKs](#uso-embebido-y-sdks) · [Benchmarks y Test262](#resultados-reproducibles) · [Roadmap](#hoja-de-ruta) · [Documentación](docs/README.md)

</div>

---

## Descripción

Negu Engine es un motor ECMAScript independiente y biblioteca embebible escrita en Rust (edición 2024), diseñado conforme a la **Especificación Técnica de Arquitectura v4.0**. Su núcleo carece de DOM, sistema de archivos, sockets o APIs de Node.js: toda capacidad externa (como `print`, carga de módulos o callbacks nativos) se inyecta explícitamente por el host.

### Principios de diseño

| Principio | Garantía técnica |
| --- | --- |
| **Cero dependencias externas** | `Cargo.lock` no contiene ningún crate de terceros (`0` entradas `source =`). |
| **Núcleo `no_std` + `alloc`** | `runtime`, `gc`, `builtins`, `bytecode` y `vm` compilan sin `std` (verificado en `wasm32-unknown-unknown`, con y sin `intl`). |
| **Seguridad de memoria aislada** | `unsafe_code = "deny"` a nivel de workspace; `unsafe` está aislado exclusivamente en [`crates/negu-ffi/src/abi.rs`](crates/negu-ffi/src/abi.rs) y, en el backend AOT opcional, en [`backends/negu-aot/crates/negu-aot-rt/src/abi.rs`](backends/negu-aot/crates/negu-aot-rt/src/abi.rs). |
| **Compilador separable** | `negu-engine` y `negu-ffi` pueden compilarse sin `compiler` para ejecutar solo bytecode `.nbc` precompilado y verificado. |
| **Bytecode portátil y verificado** | Contenedor `.nbc` v1.2 en bytes little-endian con CRC-64/XZ, independiente del layout interno de structs de Rust y validado antes de ejecutarse. |
| **Control explícito del host** | El host gestiona el bucle de eventos (`poll_jobs`), presupuestos de instrucciones/pila/heap/jobs/módulos/ICs y cancelación asíncrona (`InterruptHandle`). |

---

## Estado actual

Core y Full incorporan [colecciones ordenadas con índice diferido](docs/adr/0109-colecciones-ordenadas.md), iteración viva en `Map` y `Set`, `Map.groupBy` y `Object.groupBy`. [Pruebas y mediciones por tipo de clave](benchmarks/colecciones.md). ADR-0109 propuesto.

**Consolidación previa a Fase 7 en curso.** [Perfiles y comandos de verificación](docs/perfiles.md).
Core conserva T0/T1. Nano ejecuta bytecode externo con despacho T0 especializado sin reservar los prototipos de capa 2.
Con `fixed-handles`, Nano permite limitar y preasignar las tablas de objetos, cadenas y shapes y los vectores de marcado. El resto del heap sigue siendo dinámico.
Full incorpora depuración síncrona, Source Map v3 y locales por nombre y ámbito de PC. Nano expone `memory_breakdown()` con `fixed-handles`. El [contrato de reanudación en T0](docs/perfiles.md#puertas-para-la-fase-7) está disponible con `debug`. `negu --profiles` muestra los contratos, incluido Performance reservado sin JIT.

El [piloto T2 en Linux x86-64](backends/negu-jit/README.md#validación-del-piloto-n-y-o) verifica publicación y retirada de código y reanudación de hojas en T0 con `jit-hooks` en pruebas y diagnósticos. Las pruebas de cuota comparan T0, T1, T2 y los dos emisores AOT. ADR-0082, ADR-0083 y ADR-0084 están propuestos. Performance sigue sin activación para aplicaciones. El [diagnóstico experimental y la matriz de Q](docs/performance.md) separan el piloto de la ABI C (ADR-0088 propuesto). El laboratorio incorpora [controles de promoción](benchmarks/README.md#controles-de-promoción) con `--suite promotion` (ADR-0085 propuesto). El [barrido por entrada](docs/adr/0086-promocion-por-entrada.md) de P1 y P2 se limita al ejemplo aislado. El comando `negu-lab promotion-cost` mide [coste y amortización](docs/adr/0087-coste-y-amortizacion-t2.md) en el piloto de Linux x86-64 (ADR-0087 propuesto).
La [prueba de permisos de Q1](docs/adr/0089-comprobar-permisos-por-destino.md) cubre Linux y Windows en CI. El piloto T2 incorpora [baseline-aarch64](docs/adr/0090-emisor-baseline-linux-arm64.md) para Linux ARM64 además de Linux x86-64. ADR-0090 propuesto.

[ADR-0091](docs/adr/0091-limites-sintacticos-e-iteracion.md) propone proteger las ramas recursivas de ternarios y flechas, conservar nombres internos de clase y valores por defecto, y ampliar la resolución de promesas y la iteración. Core y Full incorporan map diferido en iteradores síncronos. La conversión de mayúsculas y el formato de fecha UTC tienen soporte regional limitado. Test262 sobre 3bdf15a6e251 registra 13 358 de 16 224 en Nano y 27 952 de 37 148 en Core y Full, sin pérdidas ni cierres inesperados.

[ADR-0094](docs/adr/0094-indices-de-array-y-proxies.md) propone compartir el almacenamiento de índices canónicos y respetar las trampas de los proxies de arrays. AU4 incorpora Immer 10.1.1 y Ajv 6.12.6 con logger desactivado. En UTC coinciden las 19 salidas con QuickJS-ng tanto en T0 como en T1.

[ADR-0093](docs/adr/0093-pila-expresiones-primarias.md) propone limitar las expresiones primarias a 120 niveles como máximo. Las pruebas de pila de 1 MiB pasaron en Linux x86-64 en release con Rust 1.97.1 y 1.100.1.

[ADR-0092](docs/adr/0092-piloto-t2-windows.md) documenta el piloto opcional de Windows MSVC. El [diagnóstico y la ABI instalada](docs/performance.md#matriz-de-validación-nativa) pasaron en x86-64 y ARM64. La [campaña de Windows](docs/performance.md#amortización-en-windows) verificó la amortización de arithmetic-calls. [ADR-0095](docs/adr/0095-diferencial-aot-msvc.md) incorpora el diferencial con LLVM y Cranelift. Tras el ajuste de COFF ARM64 de [ADR-0096](docs/adr/0096-referencias-coff-arm64.md), las [22 combinaciones en Windows](docs/performance.md#diferencial-aot-en-windows) pasaron en x86-64 y ARM64 con trazas y cuotas idénticas.

**Versión `0.1.0` — Infraestructura de Fases 0 a 6, Entrega 1 (`AU1`–`AU4`, Etapas `A` y `B`), Entrega 2 (Etapas `C` y `D`), Entrega 3 (Etapas `E`, `F` y `G`), Etapas `H`–`K`, dictamen de Fase 7 (`L`) y selección de backend T2 (`M`) completos** hasta [`ADR-0081`](docs/adr/0081-seleccion-backend-t2-y-aislamiento-negu-jit.md). En la etapa `M` (`ADR-0081`), se crea el workspace aislado `backends/negu-jit/` (`negu-jit-mir` por función + `negu-jit`, `0` dependencias externas por defecto, único `unsafe` en `wx_mem.rs` con `W^X` estricto) y la comparativa `M2` selecciona el emisor propio **`baseline-x64`** frente a `cranelift-inproc` (`22×`–`132×` menos latencia de compilación: `6.07–10.88 µs/fn`, `1.68 MiB` vs `3.61 MiB` en `release-size`, `1.34×`–`1.80×` menos tiempo en bucles `sumLoop`/`collatz`), manteniendo `cranelift-bench` solo como referencia opt-in y `has_jit = false` en Nano/Core/Full hasta la etapa `O`. El dictamen de la etapa `L` (`ADR-0080`) acredita las siete condiciones de salida sobre `cca0f11` (reforzadas con pruebas del piloto T0/T1 en `deopt_contract.rs`) y autoriza abrir la investigación experimental de Fase 7 (`M`–`Q`) en el workspace aislado `backends/negu-jit/` para **Linux x86-64** (presupuesto `2 MiB` de código, `256` funciones, `4 MiB` de metadatos; `has_jit = false` en Nano/Core/Full y las otras 5 plataformas pendientes de hardware nativo). En la etapa `K` (`ADR-0079`), se unifica `in`/`instanceof` (`Runner::eval_in`/`eval_instanceof`) entre VM y AOT, se corrigen `Heap::array_set` (`proto_epoch`), decodificación interna de `Value::HOLE`/`Value::UNINITIALIZED`, invalidez de `GlobalIcSlot` en shapes diccionario, presupuesto por llamada nativa y reglas `this` en llamadas nativo→nativo (`4/4` `differential_aot` incl. `73` salidas de `corpus.js`), se añade `--report-json` y `--gc-sections` con medición `K2` (`fibonacci` `strip`: `1.91 MB`, `app-bundle` `strip`: `2.54 MB`), la ABI C sube de forma aditiva a **`1.2.0`** (`NeguCompiledCapabilities`, `NeguContextCapabilities`, `NeguInstalledProgram`, `NeguErrorInfo`, retrocompatible con `1.0`/`1.1` incluido `NEGU_ERR_STACK_OVERFLOW` y `legacy_abi_client.c`), los 4 SDKs (C11, C++17, Python 3 y Go `cgo`) comparten el ejemplo `lifecycle` con detección gradual y el paquete P0 queda verificado fuera del árbol fuente (`53` símbolos `T`, `pkg-config`, `CMake` y `legacy_abi_client`). En la etapa `J` (`ADR-0078`), `dispatch_until` compacta la comprobación de herramientas en una sola bandera `step_hooks` con auxiliar `#[cold] #[inline(never)] run_step_hooks` (eliminando la penalización previa de `+20..40 %` de `full_idle` frente a `core_idle`; `-5.5 %..-27.7 %` frente a la línea base), `negu-gc` contabiliza 14 `AllocCategory`, `alloc_hook` opt-in (`#[cold]`) y `GcCycleStats::pause_us` con reloj inyectado, `negu-vm` añade `ResolvedLocation`, `MemoryProfile` (`maps_complete`, presión, pausa GC, correlación `Tier1Stats`), sesiones pausables/reanudables en T0 y T1 (`PausedSession`, `LocalBinding` con TDZ, `Error::NonResumable`, `ControlFlow::Break` preservado) y `ToolControlHandle` cooperativo entre hilos (`100` ciclos activar/retirar sin residuo), y `negu run` suma `--source-map` y `--profile-json` `schema_version: 2` retrocompatible separando `instruction_counter` de `monotonic_wall_ms`. En la etapa `I` (`ADR-0077`), el corredor `negu-test262` incorpora taxonomía reproducible (`--failures-json`, `--compare-passlist`), se corrigen causas compartidas (`Function.prototype.constructor` perezoso en `FixedNano` y omitido en `GeneratorFunction`, `enum`/Unicode `Other_ID_*`, métodos/accesores de clase no enumerables, `op::INC`/`op::DEC` en `BigInt`), `BigInt64Array`/`BigUint64Array` + `DataView.{get,set}Big{Int,Uint}64`, `Object.hasOwn` estático separado (`OBJECT_STATIC_HAS_OWN`) y propiedades Unicode adicionales en `RegExp`; Test262 (`tc39/test262 @ 3bdf15a6e251`, `0` crashes) sube a **`27 773`** en Core y Full (`+2 705` sobre post-`H`, `9 375` fallidas, `1 052` omitidas; `23 048/23 048` históricos sin pérdidas) y **`13 247`** en Nano (`+428` sobre post-`H`, `2 977` fallidas, `15 038` omitidas; `12 812/12 812` históricos sin pérdidas), más `AggregateError` (`21/4/0/0`) y `language/module-code` (`114/220/267/0`) en denominadores separados. En la etapa `H` (`ADR-0076`), `ShapeTable::try_set_prototype` reutiliza `proto_roots` (`h1_shapes_proto`: `2 370 → 573` shapes, `-26.9 %`), `AtomTable` incorpora `lookup_ascii` sin asignaciones en hit (`-18.0 %`), `hir` corrige la autorreferencia de `FunctionDecl`, `RegExp` soporta escapes decimales/octales Annex B y `in`/`instanceof` lanzan `TypeError` atrapables con `Symbol.hasInstance` en Core/Full; la colección independiente AU4 sube a **`18/19`** en TZ local y **`19/19`** en `TZ=UTC`. El compilador cuenta con `CompileStageMetrics`, `latin1_map`, fast-path ASCII, `LineIndex` diferido, oráculo `compile_to_nbc_reference` y plegado puro IEEE 754 (`ADR-0073`); T0 y Nano reutilizan pools vacíos en reposo (`reg_pool`/`frame_pool`, tope `512`/`64`), elevan `code` fuera del bucle y ejecutan fast-paths `Int32` puros sin tablas (`ADR-0074`, `fibonacci` `-25.4 %` en T0 / `-19.2 %` en Nano); T1 usa slots SoA `<= 48 B`, `proto_poly` lateral, estado `Megamorphic`, reserva tardía (`0 B` en reposo, `-224.00 KiB/ctx` en 100 contextos Core vacíos), `Tier1Stats` con contadores opt-in e inlining verificado en `release` (`0` llamadas fuera de línea, `ADR-0075`). Con `fixed-handles`, `FixedNano` ejecuta y verifica bytes `.nbc` crudos (`install_nbc`/`run_nbc`, `verify_borrowed` sin `alloc`) con `0` asignaciones globales ni `unsafe` en el núcleo (`FixedHeapStatus::FullFixedBuffer`, `ADR-0069`, `ADR-0072`; barrido `[32..512] KiB` en escritorio, sin certificar placas embebidas concretas). El GC compartido usa bitsets `u64`, recorte de cola y umbrales adaptativos opt-in (`ADR-0070`). `InstalledProgram` reutiliza slots generacionales sin filtrar raíces permanentes; `ProgramKind` distingue módulos ES vacíos y `eval_module` enlaza en dos fases con ciclos y caché de errores (`ADR-0071`). El formato `.nbc` v1.2 omite `Modules` vacío y codifica enteros `i32` preservando `-0.0` (retrocompatible con v1.0/v1.1). La conformidad ECMAScript sigue en desarrollo (`tc39/test262 @ 3bdf15a6e251`, `0` crashes): Nano aprueba **`13 358`** (`82,33 %` de `16 224` ejecutadas en los `17` directorios base, `conformance/nano_passlist.txt`, sobre `12 812` históricos), Core y Full aprueban **`27 952`** (`75,24 %` de `37 148` ejecutadas en los `31` directorios ampliados, `conformance/regression_passlist.txt`, sobre `23 048` históricos). El [corpus diferencial](tests/differential/corpus.js) produjo **`73`** líneas idénticas (`0 B` de diferencia) entre `quickjs-ng v0.19.0`, `negu run` (T0/T1) y `negu build --target native`. En la colección independiente de bibliotecas puras ([`tests/libraries/`](tests/libraries/manifest.json), `AU4`), **`18/19`** coinciden con `quickjs-ng v0.19.0` local y **`19/19`** bajo `TZ=UTC` (`dayjs` difiere localmente únicamente por operar `Date` en UTC-0; `ADR-0076`). `negu --profiles`, `compiled_capabilities()`, `Engine::context_capabilities`, `Nano::capabilities()` y `fixed_nano_capabilities()` separan contrato de producto, capacidades compiladas (`FixedHeapStatus`) y configuración efectiva del contexto.

La [comparativa de ADR-0059](docs/laboratorio-0059.md) incluye Boa y Moddable XS, T0 y T1, con resultados separados por perfil y formato. El laboratorio admite `negu-lab setup boa xs` y `negu-lab memory-gc`. En Linux utiliza `scripts/limit-load.sh` antes del comando para respetar los límites de carga.

[ADR-0054](docs/adr/0054-consolidacion-y-formalizacion-de-perfiles.md) documenta `negu --profiles` y la depuración de Full. [ADR-0055](docs/adr/0055-optimizacion-bucle-caliente-t1-e-ics-inline.md) compara T1 en diez cargas. La biblioteca incorpora orden de claves por índice, descriptores, `Error.cause` y métodos genéricos de Array. Core y Full añaden `AggregateError`, la jerarquía de TypedArray y `String.prototype.matchAll`.

**Disponible hoy:**

- **Pipeline completo:** `Lexer → Parser/AST → HIR → Codegen → .nbc v1.2 verificable zero-copy (Arc<[u8]>) → VM de acumulador T0/T1`.
- **Lenguaje y biblioteca estándar (subconjunto parcial; ver Test262 abajo):** ES5 y subconjunto creciente de ES6+/ES2020 (`for (let)` por iteración, arrow `this` léxico, etiquetas, `arguments`/`...rest`, TDZ de bloque, expresiones nombradas, `?.`, asignación destructuring, tagged templates, `super` y herencia estática, clases con `#privados` y `static {}`, subclases de `Error` con `error.stack`, `eval`/`new Function` opcional vía `compiler`, accesores, `Symbol`, `Map`, `Set`, `WeakMap`/`WeakSet` con *ephemerons* iterativos, `WeakRef`/`FinalizationRegistry`, `BigInt`, `ArrayBuffer`/`SharedArrayBuffer`/`Atomics` sin `unsafe`, `DataView`/9 `TypedArray`, `Proxy`/`Reflect`, `RegExp` extendido acotado, `Date` `#![no_std]` en UTC-0 con reloj inyectado por el host, `Promise`, generadores síncronos y asíncronos con rechazo de reentrada, `async`/`await`, `for await..of` y módulos ES con *live bindings*).
- **Seguridad embebible y ejecución adaptativa:** shapes diccionario *in-place* (`next_slot`/`free_slots`/`dict_index`, 8 000 `var` globales en `0.03 s`), guarda de profundidad nativa `max_native_depth` (`ADR-0043`), `join`/`flat`/`.bind()`/`Drop` de AST/`hir`/`codegen` iterativos o acotados y `RangeError` atrapable en VM, `Proxy`, `async function*` y AOT (`ADR-0048`, `ADR-0051`), VM T0 (oráculo de referencia) y T1 (ICs acotadas e inline con `proto_epoch`, `reload_frame` condicional y rutas rápidas `Int32`/arrays densos), `Compact64`, handles indexados, `ObjectKind` comprimido (`16 B`), ropes iterativos, GC mark-and-sweep preciso con OOM controlado, observabilidad estructurada (`GcCycleStats`, `HeapDiagnostics`, `Observer`, `--trace-gc`, `--profile-json`) y paquete aislado `fuzz/` + humo determinista `fuzz_smoke.rs`.
- **Internacionalización opcional:** feature aditiva `intl` (`#![no_std]`, tablas mínimas integradas para `getCanonicalLocales`, `Locale`, `NumberFormat`, `Collator` y `PluralRules`, `+23 840 B` en `negu` `release-size` y `+26 176 B` en `libnegu.so`).
- **Integración embebible:** ABI C estable `libnegu` v1.2.0 (retrocompatible con v1.0.0 y v1.1.0), SDKs oficiales C11, C++17 header-only RAII, Python 3 `ctypes` y Go `cgo`, CLI `negu` (`run` drena microtasks pendientes con `poll_jobs`, `build --target native`) y empaquetado P0 (Linux, Windows MSVC y macOS) verificado fuera del árbol fuente.
- **Compilación nativa AOT opcional (`backends/negu-aot/`):** backend por defecto **LLVM IR + `clang`** (`0` crates Rust en modo LLVM-only, `1.30 MiB`) y alternativa **`--backend cranelift`** (`cranelift-* =0.138.2`), caché inline `GlobalIcSlot`, fallback interpretado transparente y paridad diferencial `T0 == Cranelift == LLVM` (`8/8` cargas + `7/7` casos borde + `corpus.js`). Hasta **8.96×** en `arithmetic-loop` y **8.81×** en `fibonacci` frente a `T1 @nbc` ([`ADR-0034`](docs/adr/0034-decision-backend-aot-cranelift-vs-llvm.md), [`ADR-0035`](docs/adr/0035-cierre-fase-6-aot-y-comparativa.md)).

**Todavía no implementado** (alcance de Fase 7+, sin afirmar que exista):

- **T2 Baseline JIT integrado en perfiles**, **GC generacional** y **T3 Optimizing JIT**.
- Zonas horarias locales/IANA en `Date` (actualmente opera en UTC-0), `Intl` con CLDR completo y conformidad ECMAScript completa (ver desglose transparente y brechas en [Test262](#resultados-reproducibles)).

---

## Arquitectura

El flujo de dependencias es estrictamente unidireccional (`AGENTS.md` §3):

```mermaid
flowchart LR
  SRC["Fuente ECMAScript"] --> COMP["negu-compiler"]
  COMP --> BC["negu-bytecode (.nbc v1.2)"]
  BC --> VM["negu-vm (T0 / T1)"]
  VM --> RT["negu-runtime (Compact64, Strings, Shapes)"]
  VM --> GC["negu-gc (Mark-and-Sweep, Ephemerons)"]
  VM --> BI["negu-builtins (Capa 1, Capa 2, intl)"]
  ENG["negu-engine (fachada pública)"] --> COMP
  ENG --> VM
  FFI["negu-ffi (libnegu / negu.h v1.2.0)"] --> ENG
  CLI["negu-cli (run, build, inspect, benchmark)"] --> ENG
  SDK["sdk/ (C++17, Python 3, Go)"] --> FFI
```

### Estructura del workspace

| Ruta | Responsabilidad | `no_std` |
| --- | --- | :---: |
| [`crates/negu-engine`](crates/negu-engine) | Fachada pública del motor; features aditivas `compiler` e `intl`. | Sí |
| [`crates/negu-compiler`](crates/negu-compiler) | Frontend `Lexer → Parser/AST → HIR → Codegen` que emite `.nbc` v1.2. | No |
| [`crates/negu-bytecode`](crates/negu-bytecode) | Formato binario `.nbc` v1.2 (compat. v1.0/v1.1), verificador `VerifiedModule` y desensamblador. | Sí |
| [`crates/negu-vm`](crates/negu-vm) | VM de acumulador T0/T1, closures, excepciones, `Promise`/generadores/ESM, jobs e interrupciones. | Sí |
| [`crates/negu-runtime`](crates/negu-runtime) | `Compact64` (incl. `TAG_BIGINT`), `JsBigInt`, `JsString` dual Latin-1/UTF-16, `AtomTable` y `ShapeTable`. | Sí |
| [`crates/negu-gc`](crates/negu-gc) | Heap sobre handles indexados, ropes iterativos, GC preciso con *ephemerons* y límites OOM. | Sí |
| [`crates/negu-builtins`](crates/negu-builtins) | Builtins de capa 1 y capa 2, `RegExp` acotado y feature opcional `intl`. | Sí |
| [`crates/negu-ffi`](crates/negu-ffi) | ABI C estable `libnegu` (`cdylib`/`staticlib`/`rlib`), afinidad de hilo y `catch_unwind`. | No |
| [`crates/negu-cli`](crates/negu-cli) | CLI `negu` (`run [--module] [--trace-gc] [--profile-json]`, `build`, `inspect`, `benchmark`) con `FsModuleLoader`. | No |
| [`sdk/`](sdk/README.md) | SDKs oficiales C++17 header-only (`sdk/cpp/`), Python 3 `ctypes` (`sdk/python/`) y Go `cgo` (`sdk/go/`). | — |
| [`fuzz/`](fuzz/README.md) | Paquete aislado `cargo-fuzz` (0 deps en `Cargo.lock` raíz) con 3 objetivos continuos. | — |
| [`platforms/`](platforms/README.md) | `pkg-config`, `CMake` (`Negu::negu`, `Negu::negu_static`) y empaquetado P0. | — |
| [`benchmarks/`](benchmarks/README.md) | Laboratorio comparativo `negu-lab` con `rss-run` y motores de referencia fijados. | — |
| [`conformance/`](conformance/README.md) | Corredor `negu-test262` (con `flags: [async]` y `flags: [module]`) sobre `tc39/test262`. | — |
| [`docs/`](docs/README.md) | ADRs (`0001`–`0081`), guías técnicas y recursos visuales. | — |
| [`backends/negu-aot/`](backends/negu-aot/README.md) | Workspace aislado de compilación nativa AOT opcional (LLVM IR por defecto y Cranelift opt-in). | — |
| [`backends/negu-jit/`](backends/negu-jit/README.md) | Workspace aislado experimental T2 Baseline JIT (`baseline-x64` sin deps externas; `cranelift-bench` opt-in). | — |

---

## Inicio rápido

### Requisitos

- Rust estable (edición **2024**) y Cargo.
- Opcional: target `wasm32-unknown-unknown` para verificar el núcleo `no_std`; `gcc`/`clang`/`g++` y `python3` para los arneses de C ABI y SDKs.

### Uso de la CLI

```sh
# Compilar todo el workspace
cargo build --workspace

# Ejecutar JavaScript con límites explícitos (imprime 3)
cargo run -- run benchmarks/smoke.js --budget 10000 --heap-limit 16M

# Ejecutar un módulo ES (.mjs o --module)
cargo run -- run ruta/al/modulo.mjs --tier t1

# Compilar a bytecode verificable .nbc, inspeccionarlo y ejecutarlo
cargo run -- build benchmarks/workloads/closures.js --target bytecode --strip-debug -o /tmp/closures.nbc
cargo run -- inspect /tmp/closures.nbc
cargo run -- run /tmp/closures.nbc

# Compilar a ejecutable nativo (requiere compilar el backend opcional negu-aot)
cargo build --release --manifest-path backends/negu-aot/Cargo.toml
cargo run --release -- build benchmarks/workloads/fibonacci.js --target native -o /tmp/fib
/tmp/fib   # 317811

# Microbenchmark fuente vs. bytecode con salida JSON
cargo run --release -- benchmark benchmarks/workloads/closures.js --tier t1 --runs 15 --warmup 3 --json /tmp/bench.json
```

### Verificación estándar

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown
cargo build --workspace
```

---

## Uso embebido y SDKs

### Biblioteca nativa y empaquetado P0

```sh
cargo build --release -p negu-cli -p negu-ffi
./platforms/dist/package.sh target/release dist/
```

Los artefactos distribuibles de `libnegu` se compilan con `release` (`panic = "unwind"`) para preservar la captura de pánicos (`catch_unwind` → `NEGU_ERR_PANIC`). Para Windows MSVC existe `platforms/dist/package.ps1`. Consulta [`platforms/README.md`](platforms/README.md) para integración con `pkg-config` y `CMake`.

### ABI C `1.2.0` (`libnegu` / `negu.h`)

- Retrocompatible con llamadores `1.0.0` y `1.1.0` (`NeguEngineConfigV10` y `NeguEngineConfig` v1.1 validados por `struct_size` sin lectura fuera de límites; `RangeError: Maximum call stack size exceeded` no capturado mapeado a `NEGU_ERR_STACK_OVERFLOW`).
- Añade `negu_compiled_capabilities`, `negu_context_capabilities`, `negu_module_ref_count`, `negu_module_install`, `negu_program_invoke`, `negu_program_uninstall`, `negu_context_last_error_info`, `negu_context_clear_error`, `NEGU_ERR_NON_RESUMABLE` y `NEGU_ERR_INVALID_PROGRAM`.
- Expone `NEGU_VAL_BIGINT`, selección de tier (`NEGU_TIER_T0` / `NEGU_TIER_T1`), `ic_budget_bytes` y `negu_has_intl()`.
- No expone punteros físicos del heap (`NeguValue` transporta `Compact64` con handles indexados y `NeguInstalledProgram` es un handle generacional por valor).

### C++17 (header-only RAII)

```cpp
#include "negu.hpp"

negu::Engine engine;
negu::Context ctx(engine);
auto val = ctx.eval("20 + 22;");
ctx.poll_jobs();
double n = val.as_number(); // 42.0
```

### Python 3 (`ctypes`, sin dependencias externas)

```python
from negu import Engine, ExecutionTier

with Engine(instruction_budget=500_000, execution_tier=ExecutionTier.T1) as eng:
    with eng.create_context() as ctx:
        print(ctx.eval("20 + 22;").as_number())  # 42.0
        ctx.eval("var out = 0; Promise.resolve(7).then(x => { out = x * 6; });")
        ctx.poll_jobs()
        print(ctx.global_get("out").as_number())  # 42.0
```

### Go (`cgo`)

```go
runtime.LockOSThread()
defer runtime.UnlockOSThread()

eng, _ := negu.NewEngine(negu.DefaultConfig())
defer eng.Close()
ctx, _ := eng.NewContext()
defer ctx.Close()
v, _ := ctx.Eval("20 + 22;")
n, _ := v.AsNumber() // 42
```

Instrucciones de compilación, pruebas y descubrimiento de `libnegu` en [`sdk/README.md`](sdk/README.md).

---

## Resultados reproducibles

> Entorno de referencia: `AMD Ryzen 7 7730U`, Linux `x86_64` (`7.0.0-56-generic`), `rustc 1.97.1`. Detalle completo, datos metodológicos y evolución frente a `ADR-0025` en [`ADR-0031`](docs/adr/0031-cierre-deudas-fases-1-5.md).

### Conformidad `tc39/test262` (`3bdf15a6e251`)

Los directorios se ejecutan completos sin *cherry-picking*.

| Suite | Passed | Failed | Skipped | Crashed |
| --- | ---: | ---: | ---: | ---: |
| 17 dirs base — Fase 3 ([`ADR-0015`](docs/adr/0015-cierre-fase-3-test262-y-comparativa-4-motores.md)) | 3 874 | 14 442 | 12 946 | 0 |
| 17 dirs base — `ADR-0025` ([`ADR-0025`](docs/adr/0025-cierre-fase-5-test262-y-comparativa-t1.md)) | 6 823 | 15 281 | 9 158 | 0 |
| 17 dirs base — Fases 1–5 cerradas ([`ADR-0031`](docs/adr/0031-cierre-deudas-fases-1-5.md)) | **10 366** | 19 845 | 1 051 | **0** |
| 30 dirs ampliados — `ADR-0025` | 7 480 | 20 025 | 10 081 | 0 |
| 30 dirs ampliados — Fases 1–5 cerradas ([`ADR-0031`](docs/adr/0031-cierre-deudas-fases-1-5.md)) | **11 151** | 25 383 | 1 052 | **0** |
| 17 dirs base tras corregir `String.prototype.split` | 10 390 | 19 821 | 1 051 | 0 |
| 30 dirs ampliados tras la corrección | 11 175 | 25 359 | 1 052 | 0 |
| 17 dirs base — `ADR-0043`–`ADR-0047` ([`ADR-0047`](docs/adr/0047-validacion-diferencial-qjs-ratchet-test262-y-conformidad.md)) | 12 770 (`42.3%`) | 17 441 | 1 051 | 0 |
| 31 dirs ampliados (incl. `built-ins/Date` `361/614`) — [`ADR-0047`](docs/adr/0047-validacion-diferencial-qjs-ratchet-test262-y-conformidad.md) | 14 578 (`39.2%`) | 22 570 | 1 052 | 0 |
| 17 dirs base — `ADR-0048`–`ADR-0051` ([`ADR-0051`](docs/adr/0051-blindaje-conformidad-ratchet-completo-y-medicion.md)) | 13 755 (`45.5%`) | 16 456 | 1 051 | 0 |
| 31 dirs ampliados (incl. `built-ins/Date` `367/614`, `Proxy` `99/310`) — [`ADR-0051`](docs/adr/0051-blindaje-conformidad-ratchet-completo-y-medicion.md) | 15 615 (`42.0%`) | 21 533 | 1 052 | 0 |
| 17 dirs base — `ADR-0053` ([`ADR-0053`](docs/adr/0053-alcance-var-desestructuracion-rest-y-registros.md)) | **14 551** (`48.2%`) | 15 660 | 1 051 | **0** |
| 31 dirs ampliados (incl. `built-ins/Date` `367/614`, `Proxy` `99/310`) — [`ADR-0053`](docs/adr/0053-alcance-var-desestructuracion-rest-y-registros.md) | **16 409** (`44.2%`) | 20 739 | 1 052 | **0** |
| Nano, 17 directorios | 11 884 (`73.3%`) | 4 336 | 15 042 | **0** |
| Core, 17 directorios | 20 177 (`66.8%`) | 10 034 | 1 051 | **0** |
| Core y Full, 31 directorios | 23 048 (`62.0%`) | 14 100 | 1 052 | **0** |

Las tres últimas filas corresponden a [`ADR-0058`](docs/adr/0058-conformidad-fase5-objetos-destructuring-promise-regexp-set.md). Las tasas excluyen las omisiones.
Nano tiene un alcance diferente. El trabajo de CI `verify-differential-qjs` compara
la salida de QuickJS-ng, Negu y AOT y comprueba la [lista de regresión](conformance/regression_passlist.txt).
Se verificaron 23 048/23 048 casos. Tres falsos positivos anteriores de
`copyWithin` siguen como fallos en la suite por falta de desconexión de buffers.
Quedan brechas en TypedArray, RegExp, `super` en `eval` directo,
zonas horarias locales en `Date` (solo UTC-0), `Intl` con CLDR completo y casos
borde de `Proxy`/modo estricto.

```sh
cargo run --release -p negu-test262 -- run --check-passlist conformance/regression_passlist.txt
cargo run --release -p negu-test262 -- run --dirs-key dirs_split
cargo run --release -p negu-test262 -- run
cargo run --release -p negu-test262 -- run --expanded
```

### Comparativa interna T0 vs. T1 (`.nbc`, mismo binario, 9 corridas, 2 warmup)

| Carga | T0 mediana | T1 mediana | Aceleración |
| --- | ---: | ---: | ---: |
| `object-shapes.js` | 371.101 ms | **193.268 ms** | **1.92×** |
| `arithmetic-loop.js` | 5 256.065 ms | **2 927.950 ms** | **1.80×** |
| `closures.js` | 356.323 ms | **202.506 ms** | **1.76×** |
| `string-build.js` | 45.837 ms | **26.239 ms** | **1.75×** |
| `array-ops.js` | 984.689 ms | **707.733 ms** | **1.39×** |
| `fibonacci.js` | 156.822 ms | **125.713 ms** | **1.25×** |

### Comparativa AOT opcional vs. T1 `@nbc` (`ADR-0034` / `ADR-0035`)

Medido con `benchmarks/experiments/aot-compare.sh` usando `rss-run` (`n=30` en `startup`, `n=10` en el resto; detalles completos en [`ADR-0034`](docs/adr/0034-decision-backend-aot-cranelift-vs-llvm.md)):

| Carga | T1 `@nbc` | Cranelift `-O2` | LLVM `-O2` (def.) | LLVM `-O3` | Factor máx. |
| --- | ---: | ---: | ---: | ---: | ---: |
| `fibonacci` | 122.26 ms | 16.17 ms | 16.43 ms | **13.87 ms** | **8.81×** |
| `arithmetic-loop` | 2 776.83 ms | 347.64 ms | 310.01 ms | **309.99 ms** | **8.96×** |
| `string-build` | 29.78 ms | 10.91 ms | 10.84 ms | **10.11 ms** | **2.95×** |
| `array-ops` | 721.51 ms | 547.78 ms | 548.48 ms | **534.90 ms** | **1.35×** |
| `object-shapes` | 199.66 ms | 84.34 ms | **83.35 ms** | 84.33 ms | **2.40×** |
| `closures` | 194.83 ms | 35.25 ms | 34.51 ms | **32.25 ms** | **6.04×** |
| `app-bundle` | 2.82 ms | 3.88 ms | 2.93 ms | **2.69 ms** | **1.05×** |

### Tamaños de artefactos (Linux `x86_64`)

| Artefacto | `release` (`panic=unwind`) | `release-size` (`panic=abort`) |
| --- | ---: | ---: |
| `negu` (CLI, `intl=off`) | 2.01 MiB (`2 105 088 B`) | 1.09 MiB (`1 145 328 B`) |
| `negu` (CLI, `intl=on`) | 2.05 MiB (`2 147 896 B`) | 1.12 MiB (`1 169 168 B`, `+23 840 B`) |
| `libnegu.so` (`compiler=on`) | 1.90 MiB (`1 997 088 B`) | 1.21 MiB (`1 266 376 B`) |
| `libnegu.so` (`compiler=off`) | 1.33 MiB (`1 391 648 B`) | 939.15 KiB (`961 688 B`) |

### Laboratorio comparativo (`negu-lab`)

[`benchmarks/`](benchmarks/README.md) compara Negu frente a QuickJS-ng `v0.19.0`, Static Hermes (`2d30846`, rama `static_h`) y MicroQuickJS (`7dbcb77`) en modo fuente y bytecode precompilado (80/80 series, validación cruzada idéntica 10/10 incluyendo `richards` y `deltablue` de Octane; en Negu destacan el menor pico RSS en `object-shapes` con `21.73`/`21.17 MiB` y `array-ops` con `17.68`/`17.12 MiB`, `4.94`/`5.90 MiB` en `richards`/`deltablue` fuente frente a `12.62`/`17.17 MiB` en Hermes y `51.14 MiB` de MicroQuickJS en `deltablue`, y compilación `1.98`/`2.71 ms` en `richards`/`deltablue`; ver [`ADR-0052`](docs/adr/0052-cargas-richards-y-deltablue-en-laboratorio.md)):

```sh
cargo build --release -p negu-lab -p negu-cli
./target/release/negu-lab setup     # clona y compila motores externos
./target/release/negu-lab measure   # guarda reportes en benchmarks/results/
```

---

## Hoja de ruta

Próximas prioridades para **Fase 7+**:

- Diseñar y evaluar **T2 Baseline JIT**, **GC generacional** y **T3 Optimizing JIT** solo cuando la evidencia empírica justifique su coste frente al intérprete T1 y al backend AOT opcional.
- Seguir elevando la conformidad ECMAScript en Test262 (ver [`ADR-0058`](docs/adr/0058-conformidad-fase5-objetos-destructuring-promise-regexp-set.md)) y evaluar un adaptador externo opcional para `Intl` con CLDR completo.
- Reducir la brecha de velocidad de T1 frente a `quickjs-ng` (`~2.2×–14.1×` según carga en `20261226T142608Z`).

---

## Documentación y gobernanza

- [`AGENTS.md`](AGENTS.md) — invariantes arquitectónicos, convenciones de código y disciplina obligatoria de ADRs.
- [`docs/README.md`](docs/README.md) — índice completo de decisiones (`ADR-0001`–`ADR-0058`) y guías técnicas.
- `Negu Engine — Especificación Técnica de Arquitectura v4.0.pdf` — fuente de verdad normativa del proyecto.

---

## Mascota

**Pako** es la mascota oficial de Negu Engine: un pangolín de placas modulares con emblema hexagonal de cobre, símbolo de modularidad, seguridad de memoria y portabilidad.

| Versión 2D (`1024×1024`, RGBA) | Versión 3D hero (`1024×1024`, RGBA) |
| :---: | :---: |
| <img src="docs/assets/pako.png" alt="Pako 2D" width="150" /> | <img src="docs/assets/pako-hero.png" alt="Pako 3D" width="150" /> |
| [`docs/assets/pako.png`](docs/assets/pako.png) | [`docs/assets/pako-hero.png`](docs/assets/pako-hero.png) |

---

## Licencia

Distribuido bajo la licencia [MIT](LICENSE). Copyright © 2026 Deiver Vasquez.
