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

**Cierre del plan maestro R–AF (`ADR-0097`–`ADR-0113`):** la [certificación comparativa por perfil (`AF1`–`AF4`)](benchmarks/certificacion-perfiles-af.md) y [`ADR-0113`](docs/adr/0113-certificacion-comparativa-por-perfil-y-cierre-plan.md) evalúan el binario congelado `e6958cc` en Linux x86-64 (AMD Ryzen 7 7730U, `rustc 1.97.1`):

- **Mejoras acumuladas del núcleo compartido (`ADR-0097`–`ADR-0106`):** `negu-lab paired` AB/BA con remuestreo (`ADR-0097`), caché global por módulo y sondeo IC lineal (`ADR-0098`), despacho T0 sin derrames (`ADR-0099`), `CallFrame` compacto (`ADR-0100`), rutas rápidas aritméticas (`ADR-0101`), `TimSort` estable y cadenas (`ADR-0102`), IC de transición en desbordamiento y paridad Full (`ADR-0103`), separación Nano/`FixedNano` (`ADR-0104`), peephole en `codegen` (`ADR-0105`) y compactación de `Shape`/`AtomTable` (`ADR-0106`, `269,36 KiB/ctx` en 100 contextos Core vacíos, `-42,0 %` frente a `R1`). Frente a `R1` (10 cargas base, S1), Nano y Core confirman mejoras simultáneas en **`10/10`** cargas (`0,202×–0,919×` y `0,445×–0,940×`) y Full en `10/10` IC 95 % (`9/10` simultáneas), con `0` regresiones.
- **Conformidad y bibliotecas reales (`ADR-0107`–`ADR-0108`):** `tc39/test262 @ 3bdf15a6e251` (`0` crashes, `0` pérdidas) alcanza **`13 706 / 16 225` (`84,47 %`)** en Nano y **`29 506 / 37 148` (`79,43 %`)** en Core y Full (más `I6`: `AggregateError` `21/4/0/0` y `language/module-code` `116/218/267/0`). El corpus independiente `AC5` ([`tests/libraries/manifest.json`](tests/libraries/manifest.json)) cubre **`50`** bibliotecas JS puras con **`50/50`** en `TZ=UTC` (T0 y T1) y **`48/50`** en zona local (`dayjs` y `fecha` por `Date` UTC-0 `#![no_std]`).
- **T2 (`Performance`), GC y Fase 8 (`ADR-0110`–`ADR-0112`):** `Performance` sigue experimental y restringido (`has_jit = false` en Nano, Core y Full; `0,0 %` de cobertura host-invocable en `AC6` y las 10 cargas base; macOS aplazado; [`ADR-0110`](docs/adr/0110-evaluacion-performance-t2-cobertura-y-decision-por-destino.md)). La auditoría `gc-cohort-stats` opt-in ([`ADR-0111`](docs/adr/0111-analisis-necesidad-gc-generacional.md)) conserva *mark-and-sweep* en los 4 perfiles (`0,00 %–0,77 %` de tiempo de GC en cargas reales a `64 MiB`). [`ADR-0112`](docs/adr/0112-dictamen-fase-8-t3-osr-y-gc.md) mantiene abierta la Fase 7, aplaza T3, OSR y GC generacional, y rechaza GC concurrente y compactador actual.
- **Certificación embebida y AOT (`AF3`):** en verde ABI C `1.2.0` + cliente heredado `1.0/1.1`, SDKs C11/C++17/Python 3 (`4/4`)/Go (`2/2`), paquete fuera del árbol (`53` símbolos `T`, `pkg-config` y CMake dinámico/estático), pruebas release de seguridad, `FixedNano` sin asignaciones globales, herramientas Full y pila de `1 MiB` (`audit_au3 17/17`, `embedder_safety 4/4`), y AOT LLVM vs. Cranelift (`8/8` cargas `100 %` nativas, `fallback=0`, paridad exacta de `stdout`).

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
| [`docs/`](docs/README.md) | ADRs (`0001`–`0113`), guías técnicas, planes y recursos visuales. | — |
| [`backends/negu-aot/`](backends/negu-aot/README.md) | Workspace aislado de compilación nativa AOT opcional (LLVM IR por defecto y Cranelift opt-in). | — |
| [`backends/negu-jit/`](backends/negu-jit/README.md) | Workspace aislado experimental T2 Baseline JIT (`baseline-x64` y `baseline-aarch64` sin deps externas; `cranelift-bench` opt-in). | — |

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

> Entorno de certificación `AF` (`e6958cc`, [`ADR-0113`](docs/adr/0113-certificacion-comparativa-por-perfil-y-cierre-plan.md)): `AMD Ryzen 7 7730U`, Linux `x86_64` (`7.0.0-56-generic`), `rustc 1.97.1`, `clang 21.0.0`, `gcc 15.2.0`, `run-limited.sh`. Informe completo con intervalos, colas `p95`/`p99` y enlaces a muestras crudas en [certificacion-perfiles-af.md](benchmarks/certificacion-perfiles-af.md).

### Conformidad `tc39/test262` (`3bdf15a6e251`) y corpus de 50 bibliotecas

Los directorios se ejecutan completos sin *cherry-picking* (tasas calculadas excluyendo omisiones):

| Suite | Passed | Failed | Skipped | Crashed |
| --- | ---: | ---: | ---: | ---: |
| 17 dirs base — Fase 3 ([`ADR-0015`](docs/adr/0015-cierre-fase-3-test262-y-comparativa-4-motores.md)) | 3 874 | 14 442 | 12 946 | 0 |
| 17 dirs base — Fases 1–5 cerradas ([`ADR-0031`](docs/adr/0031-cierre-deudas-fases-1-5.md)) | 10 366 | 19 845 | 1 051 | 0 |
| 30 dirs ampliados — Fases 1–5 cerradas ([`ADR-0031`](docs/adr/0031-cierre-deudas-fases-1-5.md)) | 11 151 | 25 383 | 1 052 | 0 |
| Nano, 17 dirs — [`ADR-0058`](docs/adr/0058-conformidad-fase5-objetos-destructuring-promise-regexp-set.md) | 11 884 (`73,3 %`) | 4 336 | 15 042 | 0 |
| Core y Full, 31 dirs — [`ADR-0058`](docs/adr/0058-conformidad-fase5-objetos-destructuring-promise-regexp-set.md) | 23 048 (`62,0 %`) | 14 100 | 1 052 | 0 |
| Nano, 17 dirs — [`ADR-0077`](docs/adr/0077-conformidad-ecmascript-taxonomia-y-lotes-compartidos.md) | 13 247 (`81,7 %`) | 2 977 | 15 038 | 0 |
| Core y Full, 31 dirs — [`ADR-0077`](docs/adr/0077-conformidad-ecmascript-taxonomia-y-lotes-compartidos.md) | 27 773 (`74,8 %`) | 9 375 | 1 052 | 0 |
| Nano, 17 dirs — [`ADR-0091`](docs/adr/0091-limites-sintacticos-e-iteracion.md) | 13 358 (`82,33 %`) | 2 866 | 15 038 | 0 |
| Core y Full, 31 dirs — [`ADR-0091`](docs/adr/0091-limites-sintacticos-e-iteracion.md) | 27 952 (`75,24 %`) | 9 196 | 1 052 | 0 |
| **Nano, 17 dirs — [`ADR-0107`](docs/adr/0107-conformidad-test262-excepciones-clases-y-builtins.md) (`conformance/nano_passlist.txt`)** | **13 706 (`84,47 %`)** | **2 519** | **15 037** | **0** |
| **Core y Full, 31 dirs — [`ADR-0107`](docs/adr/0107-conformidad-test262-excepciones-clases-y-builtins.md) (`conformance/regression_passlist.txt`)** | **29 506 (`79,43 %`)** | **7 642** | **1 052** | **0** |

Cobertura adicional `I6` con denominadores separados (Core y Full): `built-ins/AggregateError` **`21/4/0/0`** y `language/module-code` **`116/218/267/0`**. En el corpus independiente `AC5` ([`ADR-0108`](docs/adr/0108-ampliacion-corpus-50-bibliotecas.md), `tests/libraries/manifest.json`), **`50/50`** bibliotecas JS puras coinciden con `quickjs-ng v0.19.0` en `TZ=UTC` (T0 y T1) y **`48/50`** en zona local (`dayjs` y `fecha` difieren únicamente por `Date` UTC-0 `#![no_std]`). Quedan brechas abiertas en `RegExp` (propiedades Unicode adicionales), `with`, errores tempranos/negativos, zonas horarias locales e `Intl` con CLDR completo ([etapa3b-conformidad-y-corpus.md](benchmarks/etapa3b-conformidad-y-corpus.md)).

```sh
cargo run --release -p negu-test262 -- run --profile nano --check-passlist conformance/nano_passlist.txt
cargo run --release -p negu-test262 -- run --profile core --expanded --check-passlist conformance/regression_passlist.txt
```

### Certificación comparativa por perfil (`AF1`–`AF4`, `e6958cc`)

Dos sesiones independientes emparejadas `AB/BA` (`30` pares, `100` en `startup`, IC simultáneos Bonferroni `99,5 %`, `0` pares inválidos; detalle completo en [certificacion-perfiles-af.md](benchmarks/certificacion-perfiles-af.md)):

| Comparación | Modo | Confirmadas S1 ∧ S2 | RSS menor | Observación |
| --- | --- | ---: | ---: | --- |
| Nano vs. `R1` (10 base, S1) | bytecode | **10/10** | 10/10 | `0,202×–0,919×`, `0` regresiones |
| Core vs. `R1` (10 base, S1) | bytecode | **10/10** | 10/10 | `0,445×–0,940×`, `0` regresiones |
| Full vs. `R1` (10 base, S1) | bytecode | **9/10** (`10/10` IC 95 %) | 10/10 | `0,451×–0,906×`, `0` regresiones |
| Nano vs. MicroQuickJS (10 base / 3 reservadas) | bytecode | **2/10** · **0/3** | 4/10 · 0/3 | Gana en `string-build` (`0,007×–0,008×`) y `array-ops` (`0,571×–0,627×`); `promises-burst` rechazado limpiamente |
| Core vs. QuickJS-ng (10 base / 4 reservadas) | bytecode / fuente | **2/10** · **0/4** | 2/10 · 0/4 | Gana en `array-ops` (`0,819×–0,829×`) y `object-shapes` (`0,838×–0,874×`) |
| Core vs. Boa (10 base) | fuente | **10/10** | 10/10 | `0,043×–0,478×` |
| Full vs. Static Hermes (10 base / 4 reservadas) | bytecode / fuente | **3/10** · **4/4** | **10/10 · 4/4** | Base: `startup`, `array-ops`, `app-bundle`; reservadas: `0,516×–0,591×` |
| Full vs. Core (herramientas apagadas, 10 base) | bytecode | `closures` `0,921×–0,938×` | — | Solo `richards` (`1,054×–1,069×`) supera el margen; `4/4` reservadas inconcluyentes |

### Comparativa AOT LLVM vs. Cranelift (`AF3`, `e6958cc`, `--opt 2`)

Medido sobre el mismo `.nbc` (`8/8` cargas `100 %` nativas, `fallback=0`, paridad exacta de `stdout`; tabla completa en [certificacion-perfiles-af.md](benchmarks/certificacion-perfiles-af.md#31-comparativa-aot-llvm-vs-cranelift---opt-2-misma-entrada-nbc-10-corridas-tras-1-calentamiento)):

| Carga | LLVM build+link | Cranelift build+link | LLVM ejecutable | Cranelift ejecutable | LLVM mediana | Cranelift mediana |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `startup` | 364,37 ms | 250,38 ms | 8 492 000 B | 8 500 232 B | **1,955 ms** | 1,971 ms |
| `fibonacci` | 382,81 ms | 201,93 ms | 8 496 136 B | 8 504 368 B | **17,877 ms** | 28,413 ms |
| `arithmetic-loop` | 356,63 ms | 253,74 ms | 8 496 096 B | 8 504 328 B | **103,071 ms** | 172,998 ms |
| `app-bundle` (641 fns) | 11 393,54 ms | **1 450,79 ms** | **9 870 712 B** | 13 282 720 B | **3,685 ms** | 6,218 ms |
| `rules-short` | 433,17 ms | 221,40 ms | 8 508 424 B | 8 549 424 B | **2,299 ms** | 2,316 ms |
| `service-steady` | 416,81 ms | 226,22 ms | 8 504 328 B | 8 553 520 B | 2,553 ms | **2,233 ms** |
| `host-calls` | 306,37 ms | 201,54 ms | 8 496 096 B | 8 508 424 B | 1,899 ms | **1,798 ms** |
| `promises-burst` | 326,63 ms | 212,66 ms | 8 496 168 B | 8 512 592 B | **2,228 ms** | 2,537 ms |

### Tamaños de artefactos (Linux `x86_64`, `e6958cc`)

| Artefacto | `release` (`panic=unwind`) | `release-size` (`strip`, `lto=fat`) |
| --- | ---: | ---: |
| `negu` (CLI Core) | 3 336 504 B | 1 855 056 B |
| `negu-full` (CLI Full) | 3 458 816 B | 1 909 584 B |
| `nano` (ejemplo Nano) | 1 314 464 B | 782 936 B |
| `libnegu.so` (`compiler=on`) | 3 144 384 B | 1 954 288 B |
| `minimal_host` Nano / `runtime-only` | — | 782 952 B / 1 261 328 B |
| `minimal_host` Core / Full | — | 1 705 248 B / 1 707 712 B |
| `minimal_host` Core+`intl` / Core+`aot-hooks` | — | 1 733 472 B / 1 746 888 B |

### Laboratorio comparativo (`negu-lab`)

[`benchmarks/`](benchmarks/README.md) compara Negu frente a QuickJS-ng `v0.19.0`, Static Hermes (`2d30846`, rama `static_h`), MicroQuickJS (`7dbcb77`), Boa (`v0.22`) y Moddable XS (`5ecb509`) en modo fuente y bytecode precompilado, con ensayos emparejados AB/BA (`negu-lab paired`, [`ADR-0097`](docs/adr/0097-ensayos-emparejados-negu-lab.md)):

```sh
cargo build --release -p negu-lab -p negu-cli
./target/release/negu-lab setup     # clona y compila motores externos
./target/release/negu-lab paired --base quickjs-ng --cand bin:target/release/negu:t1 --mode bytecode --suite base
```

---

## Hoja de ruta

El [plan de rendimiento y madurez · R–AF](docs/plan-maestro-negu-rendimiento-y-madurez.md) (continuación del [plan de perfiles y T2 · A–Q](docs/plan-maestro-negu-perfiles-t2.md)) quedó cerrado y certificado en [`ADR-0113`](docs/adr/0113-certificacion-comparativa-por-perfil-y-cierre-plan.md) y [certificacion-perfiles-af.md](benchmarks/certificacion-perfiles-af.md). La Fase 7 sigue abierta y la Fase 8 permanece aplazada ([`ADR-0112`](docs/adr/0112-dictamen-fase-8-t3-osr-y-gc.md)).

Prioridades abiertas ordenadas por evidencia:

1. **Rendimiento compartido (`richards`, `deltablue`, `closures`, `arithmetic-loop`, `fibonacci`) y arranque frío:** reducir el coste por llamada/iteración y la inicialización de contexto (`~1,2–2,0 ms`) para cerrar las brechas frente a `mquickjs`, `quickjs-ng` y Static Hermes.
2. **Test262 hacia `95 %` en Core y Full:** atacar los grupos mayoritarios restantes (`Expected a TypeError`, `wrong_negative_error`, `Expected a Test262Error`, propiedades Unicode en `RegExp`, `with`).
3. **Piloto T2 y plataformas (`AB5`):** implementar transición JS→T2 y retirada por función (reemplazando `retire_all()`), re-ejecutar `q-linux-arm64` y `q-windows-*` post-3B y validar **macOS** cuando haya ejecutores nativos.
4. **Sondas comparativas v4.0 §22:** añadir medición aislada de pico de heap y memoria incremental por contexto en QuickJS-ng.

---

## Documentación y gobernanza

- [`AGENTS.md`](AGENTS.md) — invariantes arquitectónicos, convenciones de código y disciplina obligatoria de ADRs.
- [`docs/README.md`](docs/README.md) — planes de trabajo, decisiones de arquitectura y guías técnicas.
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
