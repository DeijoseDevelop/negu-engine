# AGENTS.md — Negu Engine

Guía operativa para cualquier agente o persona que desarrolle en este
repositorio. Su propósito es que el proyecto llegue a su objetivo final: un
motor ECMAScript modular, verificable y embebible escrito en Rust, conforme a
la especificación técnica de arquitectura v4.0 (PDF en la raíz del repo).

**Regla de oro:** la especificación v4.0 es la fuente de verdad. Si este
documento y la especificación divergen, gana la especificación y se corrige
este archivo.

---

## 1. Identidad y criterio de éxito

- Negu Engine es una biblioteca embebible y un motor ECMAScript independiente.
  Lema arquitectónico: *Efficiency by architecture — Modular, Embeddable,
  Portable*.
- El éxito se demuestra con ventajas **reproducibles, estadísticamente
  significativas y auditables** bajo el laboratorio comparativo. Está
  prohibido declarar superioridad (rendimiento, memoria, arranque) sin
  medición publicada.
- El motor es independiente del host: sin DOM, sin APIs de Node.js, sin
  sockets, sin sistema de archivos en el núcleo. Toda interacción externa
  entra por capacidades explícitas inyectadas por el host.

## 2. Estado actual (actualizar al cambiar)

**Portabilidad en curso** (ADR-0123 a ADR-0128 aceptados).
[ADR-0129 propuesto](docs/adr/0129-validacion-android-lite.md) añade
[controles PM2](platforms/android/pm2.md) de concurrencia y estabilidad en
Linux (17 pruebas por variante), 12 selecciones de APK divididos y ensayos
en AVD temporal. En Android 16 ARM64 físico (4 KiB) pasaron 34/34 pruebas,
4/4 cierres multiventana y ambas instalaciones divididas por variante. La
[ABI C 1.3.0](docs/planes/informe-interoperabilidad-1.3.md) exporta 87
funciones en Linux x86-64. [PM0 y PM1](platforms/tests/portable/README.md)
cubren los clientes 1.0–1.2, C11 y C++17 en ambas variantes de Core.
El [SDK Kotlin/JNI](sdk/android/README.md) y la [app externa con Prefab y R8](platforms/tests/android-app/README.md)
siguen experimentales. La [matriz x86-64](platforms/portable.md) de Android
7.0 (4 KiB), 15 (4 y 16 KiB) y 16 (4 KiB) pasó 136/136 pruebas con CheckJNI.
Android 15 y 16 suman 6/6 ensayos de ciclo de vida y 12/12 cierres multiventana.
El [piloto ARM64 PM6](platforms/android/pm6/README.md) de ADR-0130 propuesto mide
1/2/10 sesiones y verifica referencias débiles tras 1000 cierres por variante.
[ADR-0131 propuesto](docs/adr/0131-perfilado-y-arranque-android.md) documenta
el muestreo nativo, 200 arranques release, recuperación y contrato con pila
limitada a 1 MiB. Pendientes energía atribuible, descarga y certificación. SwiftPM sigue experimental.

**AL–AO en curso** (ADR-0119 a ADR-0122 propuestos). La [primera campaña](benchmarks/al-ao.md)
registra mínimos de escritorio de FixedNano entre 32 y 391 KiB, host Nano
release-size de 841 304 B, reserva inicial de IC de 16 entradas y argumentos
síncronos locales hasta cuatro valores en ABI 1.2. AN compara herramientas
sobre cuatro imágenes T1 y verifica ocho cargas con cada emisor AOT.
AO experimenta con retirada por generación y llamadas JS a hojas con
`jit-hooks`. AO4 sigue cerrado y Nano, Core y Full mantienen `has_jit = false`.

**Etapas AH–AK completadas (`ADR-0115`–`ADR-0118` propuestos, siguiente etapa: `AL`):** el [informe consolidado AH–AK](benchmarks/ah-ak.md) cierra el bloque común sobre AG con: arranque/bootstrap e instalación por lotes (`ADR-0115`, `f5b5178`; `context_create_ns −47,0 % / −59,4 % / −60,0 %`), ropes `Tail` (`TAIL_BYTES = 10`), `JSON.parse` con buffer reutilizado y umbral inicial GC `384 KiB` (`ADR-0116`, `fc16eda`; `multi_instance` 100 vacíos Nano `61,92` / Core `155,44` / Full `155,48 KiB/ctx`, `string-build` RSS Core `0,676–0,678×`, `persistent_bench` `−30,3 %` a `−62,5 %` en 3/4 cargas en los 3 perfiles), despacho `dispatch_until<const HOOKS: bool>` sin `vm_roots!`, `reg_top` en `Runner`, capturas inmutables `captured_by_value` y `STORE_GLOBAL` único (`ADR-0117`, `463b89a`), y rutas rápidas AK1–AK2 (`GET_PROP`/`SET_PROP` IC-antes-de-`atom_map`, `object_base_shape`, `try_alloc_ordinary_fast`, `try_array_push_fast`, escaneo `!tier1_on`) más compilador `FxHash` sin copia AK3 con paridad SHA-256 exacta en 8 `.nbc` (`ADR-0118`). Frente a AG (`ak-final-ag-*`, S1/S2, `0` inválidos): Core y Full logran `10/10` mejoras de pared (`object-shapes 0,724/0,790×` Core, `0,719/0,821×` Full; `deltablue 0,834–0,853×`; `richards 0,841–0,913×`; compromiso Nano `arithmetic-loop 1,038/1,059×` asignado a AL2). Frente a rivales (`ak-final-rival-*`, bytecode): se preservan `array-ops` `3/3`, Core conquista **`object-shapes` vs. `quickjs-ng` (`0,738/0,714×`)**, Full mantiene `startup 0,382–0,399×`, `app-bundle 0,672–0,696×` y RSS `10/10` vs. Hermes; Test262 `13 706/13 706` (Nano) y `29 506/29 506` (Core/Full), `50/50` bibliotecas (`TZ=UTC`, T0/T1), diferencial `73/73` (`diff -u` 0 B) y `check-nano-symbols.sh` en `0`. Core y Full instalan `Map`, `Set`, `WeakMap` y `WeakSet` globales como no enumerables. Las metas aspiracionales parciales y brechas `> 30 %` (AK5) pasan a AL, AM y AN.

**Línea base AG1–AG7 completada (`ADR-0114` propuesta, siguiente etapa: `AH`):** sin modificar ningún crate del núcleo del motor, la [línea base AG](benchmarks/ag-linea-base.md) sobre `eeb4165` amplía `negu-lab` (IC simultáneos Bonferroni en tiempo y RSS/heap/throughput/primera respuesta, detección `masked_by_launcher`, `analyze-pairs`, `verify-af` con `23` corridas/`173` cargas y `0` discrepancias), añade calibración de bytes (`≤ 0,240 %` en Negu Core/Full y QuickJS-ng; directa `0,000 %`), explica `96,75 %–100,45 %` del tiempo de pared del arranque frío (`--noop` + `--single-shot`, `n = 100` pares), fija 56 corridas emparejadas S1/S2 (`0` inválidos, `0` errores de salida, incluyendo `minimal_host`, Moddable XS `.xsb`, JerryScript `v3.0.0` `.snap`, JSC y V8 vía Node; `d8` y SpiderMonkey `sin evidencia`), mide 4 programas persistentes + 3 controles (AG4), sella 4 aplicaciones independientes para AQ (`16/16` compat, cero tiempos divulgados, AG5) y publica la atribución AG7 (5 ejes, `vm_work_profile` ON/OFF, `size`/`nm`/`objdump` y top 3 fuentes de ahorro por perfil).

**Cierre del plan maestro R–AF (`ADR-0097`–`ADR-0113`):** la [certificación comparativa por perfil (`AF1`–`AF4`)](benchmarks/certificacion-perfiles-af.md) y [ADR-0113](docs/adr/0113-certificacion-comparativa-por-perfil-y-cierre-plan.md) congelan `e6958cc` en Linux x86-64 (AMD Ryzen 7 7730U, `rustc 1.97.1`, `run-limited.sh`):

- **Laboratorio y núcleo compartido (`ADR-0097`–`ADR-0106`):** `negu-lab paired` AB/BA con remuestreo de pares completos e IC simultáneos Bonferroni 99,5 % (`ADR-0097`), caché global por módulo + sondeo IC lineal (`ADR-0098`), despacho T0 sin derrames (`ADR-0099`), `CallFrame` compacto + `frame_extras` (`ADR-0100`), rutas rápidas aritméticas (`ADR-0101`), `TimSort` estable y fast-path de strings (`ADR-0102`), IC de transición en desbordamiento y paridad `VmContext` en Full (`ADR-0103`), separación Nano/`FixedNano` (`ADR-0104`), peephole sensible a saltos en `codegen` (`ADR-0105`) y compactación de `Shape`/`AtomTable` (`ADR-0106`, `multi_instance` `empty` 100 Core `269,36 KiB/ctx`, `-42,0 %` frente a `R1`).
- **Conformidad y bibliotecas (`ADR-0107`–`ADR-0108`):** Test262 (`tc39/test262 @ 3bdf15a6e251`, `0` crashes, `0` pérdidas) sube a **`13 706 / 16 225` (`84,47 %`, `+348`)** en Nano (`conformance/nano_passlist.txt`) y **`29 506 / 37 148` (`79,43 %`, `+1 554`)** en Core y Full (`conformance/regression_passlist.txt`), más `I6` `built-ins/AggregateError` `21/4/0/0` y `language/module-code` `116/218/267/0`. El corpus independiente `AC5` (`tests/libraries/manifest.json`) crece a `50` bibliotecas JS puras con **`50/50`** en `TZ=UTC` (T0 y T1) y **`48/50`** en zona local (`dayjs` y `fecha` por `Date` UTC-0 `#![no_std]`).
- **Evaluación T2, GC y Fase 8 (`ADR-0110`–`ADR-0112`):** `Performance` (T2) permanece experimental y restringido (`has_jit = false` en Nano/Core/Full; `0,0 %` de cobertura host-invocable en `AC6` y las 10 cargas base; solo `arithmetic-calls` amortiza; macOS aplazado; [ADR-0110](docs/adr/0110-evaluacion-performance-t2-cobertura-y-decision-por-destino.md)). La auditoría `gc-cohort-stats` opt-in (`ADR-0111`) mide `0,00 %–0,77 %` de tiempo de GC en cargas reales a `64 MiB` y conserva *mark-and-sweep* en los 4 perfiles. [ADR-0112](docs/adr/0112-dictamen-fase-8-t3-osr-y-gc.md) mantiene abierta la Fase 7, aplaza T3, OSR y GC generacional, y rechaza GC concurrente y compactador actual.
- **Certificación `AF1`–`AF4` (`e6958cc`):** frente a `R1` (10 base, S1), Nano logra `10/10` sim., Core `10/10` sim. y Full `10/10` IC 95 % (`9/10` sim.), con `0` regresiones. Frente a referencias (confirmadas simultáneas en S1 ∧ S2): Nano/MicroQuickJS `2/10` base y `0/3` reservadas (`promises-burst` rechazado limpiamente con `ReferenceError: Promise is not defined`); Core/QuickJS-ng `2/10` base (bytecode y fuente) y `0/4` reservadas; Core/Boa `10/10` (fuente); Full/Static Hermes `3/10` base (bytecode y fuente) y **`4/4` reservadas** (`0,516×–0,591×`, RSS menor en `10/10` base y `4/4` reservadas); Full vs. Core `closures` `0,921×–0,938×` y `richards` `1,054×–1,069×`. En `AF3` pasan ABI C `1.2.0` + heredada `1.0/1.1`, SDKs C11/C++17/Python 3 (`4/4`)/Go (`2/2`), paquete fuera del árbol (`53` símbolos `T`), pruebas release de seguridad/herramientas/pila `1 MiB` (`audit_au3 17/17`, `embedder_safety 4/4`) y AOT LLVM vs. Cranelift (`8/8` cargas `100 %` nativas, `fallback=0`, paridad exacta). Tamaños `release-size`: `mh/nano 782 952 B` (`check-nano-symbols.sh` salida `0`), `mh/nano-fixed-handles 782 560 B`, `mh/runtime-only 1 261 328 B`, `mh/core 1 705 248 B`, `mh/full 1 707 712 B`, CLI `negu 1 855 056 B`, `libnegu.so 1 954 288 B`.

Core y Full incorporan [colecciones ordenadas con índice diferido](docs/adr/0109-colecciones-ordenadas.md), iteración viva en `Map` y `Set`, `Map.groupBy` y `Object.groupBy`. [Pruebas y mediciones por tipo de clave](benchmarks/colecciones.md). ADR-0109 propuesto.

El [piloto T2 en Linux x86-64](backends/negu-jit/README.md#validación-del-piloto-n-y-o) verifica publicación y retirada de código y reanudación de hojas en T0 con `jit-hooks` en pruebas y diagnósticos. Las pruebas de cuota comparan T0, T1, T2 y los dos emisores AOT. ADR-0082, ADR-0083 y ADR-0084 están propuestos. Performance sigue sin activación para aplicaciones. El [diagnóstico experimental y la matriz de Q](docs/performance.md) separan el piloto de la ABI C (ADR-0088 propuesto). El laboratorio incorpora [controles de promoción](benchmarks/README.md#controles-de-promoción) con `--suite promotion` (ADR-0085 propuesto). El [barrido por entrada](docs/adr/0086-promocion-por-entrada.md) de P1 y P2 se limita al ejemplo aislado. El comando `negu-lab promotion-cost` mide [coste y amortización](docs/adr/0087-coste-y-amortizacion-t2.md) en el piloto de Linux x86-64 (ADR-0087 propuesto).
La [prueba de permisos de Q1](docs/adr/0089-comprobar-permisos-por-destino.md) cubre Linux y Windows en CI. El piloto T2 incorpora [baseline-aarch64](docs/adr/0090-emisor-baseline-linux-arm64.md) para Linux ARM64 además de Linux x86-64. ADR-0090 propuesto.

[ADR-0091](docs/adr/0091-limites-sintacticos-e-iteracion.md) propone proteger las ramas recursivas de ternarios y flechas, conservar nombres internos de clase y valores por defecto, y ampliar la resolución de promesas y la iteración. Core y Full incorporan map diferido en iteradores síncronos. La conversión de mayúsculas y el formato de fecha UTC tienen soporte regional limitado. Test262 sobre 3bdf15a6e251 registra 13 358 de 16 224 en Nano y 27 952 de 37 148 en Core y Full, sin pérdidas ni cierres inesperados.

[ADR-0094](docs/adr/0094-indices-de-array-y-proxies.md) propone compartir el almacenamiento de índices canónicos y respetar las trampas de los proxies de arrays. AU4 incorpora Immer 10.1.1 y Ajv 6.12.6 con logger desactivado. En UTC coinciden las 19 salidas con QuickJS-ng tanto en T0 como en T1.

[ADR-0093](docs/adr/0093-pila-expresiones-primarias.md) propone limitar las expresiones primarias a 120 niveles como máximo. Las pruebas de pila de 1 MiB pasaron en Linux x86-64 en release con Rust 1.97.1 y 1.100.1.

[ADR-0092](docs/adr/0092-piloto-t2-windows.md) documenta el piloto opcional de Windows MSVC. El [diagnóstico y la ABI instalada](docs/performance.md#matriz-de-validación-nativa) pasaron en x86-64 y ARM64. La [campaña de Windows](docs/performance.md#amortización-en-windows) verificó la amortización de arithmetic-calls. [ADR-0095](docs/adr/0095-diferencial-aot-msvc.md) incorpora el diferencial con LLVM y Cranelift. Tras el ajuste de COFF ARM64 de [ADR-0096](docs/adr/0096-referencias-coff-arm64.md), las [22 combinaciones en Windows](docs/performance.md#diferencial-aot-en-windows) pasaron en x86-64 y ARM64 con trazas y cuotas idénticas.

Versión 0.1.0 — Fases 0, 1, 2, 3, 4, 5 y 6 con infraestructura completa;
conformidad ECMAScript todavía en progreso (sin declarar conformidad completa):
(laboratorio + `Compact64` + handles indexados + VM de acumulador T0/T1
adaptativo con ICs acotadas e inline + heap/GC mark-and-sweep con *ephemerons*
y `ObjectKind` comprimido a `16 B` + ropes iterativos + shapes con caché
`proto_roots` + strings duales + builtins de capa 1 y capa 2 incl. `Date`
`#![no_std]` en UTC-0 + `eval`/`new Function` + clases con `#privados`,
`static {}`, `super` y herencia estática + `WeakRef`/`FinalizationRegistry` +
`SharedArrayBuffer`/`Atomics` sin `unsafe` + `BigInt` + `RegExp` extendido
acotado + `Promise`/generadores/`async function*`/`for await..of`/
`async`/`await`/módulos ES + `?.`, destructuring assignment y tagged templates
+ seguridad de pila nativa `max_native_depth` y rechazo de reentrada en
generadores + feature aditiva `intl` + formato `.nbc` v1.2 verificable
zero-copy compatible con v1.0/v1.1 + frontend ECMAScript + ABI C estable
`libnegu`/`negu.h` v1.2.0 retrocompatible + SDKs oficiales C11, C++17, Python 3 y Go
+ CLI `negu` con drenado de `poll_jobs`, `benchmark`, `--trace-gc`,
`--profile-json` y `build --target native` + observabilidad estructurada
`Observer`/`HeapDiagnostics` + paquete aislado `fuzz/` + humo determinista +
backend AOT opcional aislado `backends/negu-aot/` (LLVM IR + `clang` por defecto
y `--backend cranelift` opt-in, con caché `GlobalIcSlot`, fallback interpretado
transparente y paridad diferencial `8/8 + 7/7`) + jobs `verify-go-sdk`/
`verify-miri`/`verify-aot`/`verify-differential-qjs` en CI + perfiles
`release-size`/`release-fast` + empaquetado P0).

Existe: pipeline end-to-end completo (`Lexer → Parser/AST → HIR → Codegen →
.nbc v1.2 verificable zero-copy vía Arc<[u8]> → VM T0/T1 de acumulador sobre
Compact64/UpvalueCell → CLI run [--module] [--trace-gc] [--profile-json] /
build / inspect / benchmark [--tier t0|t1]`), presupuesto de
instrucciones/pila/heap/jobs/módulos/ICs por instancia, cancelación asíncrona
no capturable (`InterruptHandle`), cola FIFO de jobs controlada por el host
(`enqueue_job`/`poll_jobs`), reentrada recursiva GC-safe (`Rc<dyn Fn>` +
`HostCallGuard`), biblioteca moderna de capa 2 (`Symbol`, `Map`, `Set`,
`WeakMap`/`WeakSet` con *ephemerons*, `WeakRef`/`FinalizationRegistry`,
`BigInt`, `ArrayBuffer`/`SharedArrayBuffer`/`Atomics`/`DataView`/11
`TypedArray` (incl. `BigInt64Array`/`BigUint64Array`), `Proxy`/`Reflect`, `RegExp` acotado con `d`/`v`/grupos
nombrados/lookbehind/`\p{...}`/índices, `Promise`, generadores síncronos y
asíncronos, `async`/`await`, `for await..of`, `eval`/`new Function` con
`EvalCompiler` opcional, clases con `#privados` y `static {}`, módulos ES con
`ModuleLoader` y *live bindings*), feature aditiva `intl` (`#![no_std]`, tablas
mínimas integradas, `+23 840 B` en `negu` `release-size` y `+26 176 B` en
`libnegu.so`), ABI C estable (`crates/negu-ffi/include/negu.h`,
`libnegu.so`/`.a`/`.dll`/`.dylib`, SemVer ABI `1.2.0` retrocompatible con
`1.0.0`/`1.1.0` vía `NeguEngineConfigV10`/`struct_size`, `NEGU_VAL_BIGINT`, `negu_has_intl`, afinidad
de hilo, `catch_unwind`, arnés C11 `c_abi.c`, cliente heredado `legacy_abi_client.c`, ejemplos `lifecycle`), SDKs oficiales C11 (`sdk/c/`), C++17
header-only (`sdk/cpp/`), Python 3 `ctypes` (`sdk/python/`) y Go `cgo`
(`sdk/go/`), observabilidad GC/VM (`GcCycleStats`, `HeapDiagnostics`,
`Heap::set_gc_hook`, `Observer`, `Engine::heap_diagnostics`), empaquetado P0
(`pkg-config`, `CMake`, `package.sh`/`package.ps1`, workflows
`ci.yml`/`release.yml`), pruebas unitarias, diferenciales (fuente vs. `.nbc`
sobre las 8 cargas coincidiendo con QuickJS-ng, Static Hermes y MicroQuickJS),
estrés GC/OOM/ephemerons/promesas, fuzzing aislado (`fuzz/` + `fuzz_smoke.rs`
y verificador `.nbc`, incluyendo verificación sin `compiler` y target
`wasm32-unknown-unknown` con y sin `intl`), laboratorio comparativo `negu-lab`
(`ADR-0002`..`ADR-0004`, `ADR-0026`, `ADR-0027`, `ADR-0031`, `ADR-0052`) con
80/80 series y validación cruzada 10/10 en los 4 motores (incl. `richards` y
`deltablue` standalone de Octane aisladas en `benchmarks/workloads/`), corrida real `tc39/test262`
(`3bdf15a6e251`, incl. `flags: [async]` y `flags: [module]`):
Referencia de ADR-0077 para Nano con 13 247 aprobadas de 16 224 ejecutadas en los 17 directorios base (`conformance/nano_passlist.txt`, sobre 12 812 históricas y 12 819 post-H, `ADR-0067`, `ADR-0077`).
Core 20 177 aprobadas y 10 034 fallidas en la referencia base previa. Core y Full 27 773 aprobadas,
9 375 fallidas y 1 052 omitidas en los 31 directorios ampliados (0 crashes; `ADR-0077`, +2 705 sobre 25 068 post-H).
La lista histórica de regresión Test262 (`conformance/regression_passlist.txt`) verifica
23 048/23 048 históricos sin pérdidas y queda ampliada a 27 773/27 773 tanto en Core como en Full (`ADR-0077`).
Cobertura adicional `I6` con denominadores separados: `built-ins/AggregateError` `21/4/0/0` y `language/module-code` `114/220/267/0` en Core y Full (`ADR-0077`).
Corpus diferencial de tres vías (`quickjs-ng v0.19.0`, `negu run` y
`negu build --target native`, `tests/differential/corpus.js`, 73 salidas, diff 0 B),
corpus independiente AU4 (`tests/libraries/`, `18/19` frente a `qjs v0.19.0` local, `19/19` en `TZ=UTC`, `ADR-0066`, `ADR-0076`),
`Math.random` inyectado por host, `String.prototype.substr` (Annex B), `String.prototype.normalize` (Unicode 16.0.0 en capa 2, ausente en Nano),
`for..in` con prototipos/sombreado/`Proxy`, `def_native` y `.constructor` no enumerables, `JSON.parse` con `SyntaxError` real, iteración Unicode de strings (`ADR-0065`),
`new.target` y subclases de `Array`/`Map`/`Set`/`Error` (`ADR-0064`),
flechas con rest/coma final, `of`/`static` contextuales, `{__proto__: x}` y profundidad iterativa segura en pila de 1 MiB (`ADR-0063`),
continuaciones `await` trazables por GC (3×100k en 64 MiB + 100k en 256 MiB) y ráfaga de 5 000 promesas en CLI (`ADR-0062`),
`array.length`, `LOAD_GLOBAL`/`TYPEOF_GLOBAL` con `ReferenceError` e iteradores reales en `Array.from` (`ADR-0061`),
shapes diccionario *in-place* (8 000 `var` globales en `0.03 s`), alcance correcto de
`var` en bloques/`for`/`catch` (Annex B.3.5)/`static {}`, predeclaración de
patrones sin clobbering, opcodes `COPY_DATA_PROPS`/`CHECK_OBJ_COERCIBLE`/
`TO_PROP_KEY`, `Object.assign`/`slow_get_elem` y Octane sin `NaN`
(`Richards: 289`, `DeltaBlue: 367`, `SCORE: 325`),
blindaje iterativo de `join`/`flat`/`.bind()`/AST/`hir`/`codegen` con
`RangeError` atrapable en VM/Proxy/async*/AOT, `ToPrimitive` completo
(`Date[Symbol.toPrimitive]`), `parse_js_string_number` (`0x`/`0b`/`0o`),
iterables en `arguments`/spread/`Array.prototype.{values,keys,entries,flatMap}`,
getters/`Proxy` en JSON + `reviver`, `this` en campos de clase, metadatos
`.name`/`.length` en constructores nativos (`EvalError`/`URIError`,
`Function.prototype.toString`) y cumplimiento de `'use strict'` en
VM/compilador/AOT, cero dependencias externas en el workspace raíz, `unsafe`
aislado exclusivamente en `crates/negu-ffi/src/abi.rs` (y en el workspace
opcional aislado `backends/negu-aot/` únicamente en
`crates/negu-aot-rt/src/abi.rs`), medición de RSS vía `rss-run` (incluyendo
estudio multi-instancia en `ADR-0018`, comparativa AOT en `ADR-0034` y
re-medición `20261226T142608Z` en `ADR-0051`, ampliación `20261226T145700Z` en `ADR-0052` y certificación `AF` en `ADR-0113`), y decisiones
`ADR-0001`..`ADR-0113`.

[Perfiles](docs/perfiles.md) formalizados en ADR-0054 y ampliados con `FixedHeapStatus`, `CompiledCapabilities`, `ContextCapabilities` (`ADR-0068`) y `fixed_nano_capabilities` (`ADR-0072`).
`minimal_host` (`release-size`, `e6958cc`, `ADR-0113`): Nano `782 952 B`, `runtime-only` `1 261 328 B`, Core `1 705 248 B`, Full `1 707 712 B` (referencia histórica `ADR-0068`: `730 280` / `1 161 168` / `1 562 136` / `1 564 232 B`). Core predeterminado,
Nano T0 con estado moderno ausente, ruta fija `FixedNano` con verificación prestada `verify_borrowed` y `0` asignaciones globales (`FullFixedBuffer`, `ADR-0069`, `ADR-0071`, `ADR-0072`; medidas de escritorio sin certificar placas embebidas concretas), GC compartido con bitsets `u64`, recorte de cola y política adaptativa opt-in (`ADR-0070`), `InstalledProgram` generacional, `ProgramKind` y enlace ES en dos fases (`ADR-0071`), `.nbc` v1.2 compacto sin `Modules` vacío y con `Constant::Int32` preservando `-0.0`, compilador instrumentado con `latin1_map`, `LineIndex` diferido y plegado puro IEEE 754 (`ADR-0073`), T0/Nano con pools acotados (`512`/`64`), `code` elevada y fast-paths `Int32` sin tablas (`ADR-0074`), T1 con slots SoA `<= 48 B`, `proto_poly`, `Megamorphic`, reserva tardía (`0 B` en reposo, `-224.00 KiB/ctx` en 100 Core vacíos), `Tier1Stats` opt-in e inlining `release` verificado (`ADR-0075`), runtime/biblioteca `H1`–`H6` con `proto_roots` en `try_set_prototype`, `lookup_ascii`, autorreferencia de `FunctionDecl`, escapes Annex B en `RegExp` e `in`/`instanceof` atrapables con `Symbol.hasInstance` (`ADR-0076`), y Full con mapas v3 externos, locales por ámbito de PC, `step_hooks`/`#[cold]` en `dispatch_until`, 14 `AllocCategory` + `pause_us` con reloj inyectado, `MemoryProfile`, `PausedSession` T0/T1, `ToolControlHandle` cooperativo y `--profile-json` `schema_version: 2` (`ADR-0078`), además de AOT `K1`–`K2` (`eval_in`/`eval_instanceof` compartidos, `Heap::array_set` `proto_epoch`, sentinels internos AOT, `GlobalIcSlot` desactivado en diccionario, presupuesto en recursión nativa, `--report-json` y `--gc-sections`), ABI C `1.2.0`, SDKs alineados y paquetes verificados fuera del árbol (`ADR-0079`), y dictamen favorable (condicionado por plataforma) de apertura experimental de Fase 7 en `backends/negu-jit/` para Linux x86-64 (`ADR-0080`, `has_jit = false` en Nano/Core/Full), más selección de backend T2 `baseline-x64` (`0` deps externas, `6–11 µs/fn`, `cranelift-bench` opt-in solo para `M2`) y MIR incremental por función en el workspace aislado `backends/negu-jit/` (`ADR-0081`, único `unsafe` en `wx_mem.rs`, aún sin conectar a `negu-vm`). ADR-0060 separa las reservas de Nano y verifica
la reanudación en T0 con GC e interrupciones. Performance
reservado para Fase 7.
T1 valida escrituras por época (ADR-0055). La capa esencial amplía Object, Error,
Array y String. Core y Full incluyen AggregateError, Promise.any y la jerarquía
TypedArray (ADR-0056). El runtime nativo activa `aot-hooks` de forma explícita. El laboratorio admite
`negu-nano`, `negu`, `negu-full`, Boa y XS. ADR-0059 incorpora inmediatos,
saltos fusionados, dos receptores por IC heredada y `memory-gc`.

**No existe todavía** (no fingir que existe):

- T2 Baseline JIT integrado en perfiles, GC generacional, T3 Optimizing JIT, `Intl` con CLDR
  completo ni conformidad ECMAScript completa (ver línea base en `ADR-0031` y
  evolución en README).

## 3. Invariantes arquitectónicos (no negociables)

1. **Flujo de dependencias unidireccional:**
   `negu-compiler` → `negu-bytecode` → `negu-vm` → `negu-runtime`.
   `negu-engine` es la única fachada pública. Ninguna capa inferior puede
   depender de una superior. Los crates `negu-gc` y `negu-builtins` cuelgan
   del runtime, nunca del compilador.
2. **Núcleo `no_std` + `alloc`:** `negu-runtime`, `negu-vm`, `negu-bytecode`,
   `negu-gc` y `negu-builtins` no usan `std`. Solo `negu-compiler`,
   `negu-cli` y `negu-ffi` (en su frontera) pueden usar `std`. Verificar con
   `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`.
3. **El bytecode no depende del layout de structs de Rust.** Cuando exista
   `.nbc`, su formato se define en bytes, no con `#[repr(Rust)]` serializado.
4. **Compilador separable del runtime:** `negu-engine` compila sin
   `negu-compiler` (feature `compiler` opcional).
5. **Perfil semántico ≠ backend de ejecución:** Negu Nano/Core/Full/
   Performance son configuraciones del mismo núcleo, no forks. Las features
   de Cargo son aditivas; prohibidas las combinaciones implícitamente
   excluyentes.
6. **`unsafe` denegado por defecto** (`unsafe_code = "deny"` a nivel
   workspace). Cuando GC/VM/FFI lo necesiten, se habilita por crate con
   justificación en un ADR, aislamiento en módulos pequeños y revisión de
   cada bloque.
7. **Cero dependencias innecesarias.** El workspace actual tiene cero
   dependencias externas. Cada dependencia nueva exige ADR con alternativas
   evaluadas y coste de tamaño binario medido.
8. **El host controla el bucle de eventos.** El motor mantiene la cola de
   microtasks ECMAScript; el host decide cuándo drenarla (`poll_jobs`).

## 4. Disciplina de ADR — obligatoria

**Toda funcionalidad nueva, decisión arquitectónica, cambio de formato,
dependencia nueva o desviación de la especificación requiere un ADR antes
de fusionarse.** Los experimentos pueden vivir en ramas sin ADR, pero no
entran a la rama principal sin él.

### Ubicación y ciclo de vida

- Archivos: `docs/adr/NNNN-titulo-kebab-case.md` (numeración correlativa,
  nunca se reutiliza un número).
- Plantilla obligatoria: `docs/adr/0000-plantilla.md`.
- Estados: `propuesto` → `aceptado` | `rechazado`. Un ADR aceptado solo se
  invalida mediante otro ADR que lo marque como `reemplazado por ADR-NNNN`.
  Los ADRs no se borran ni se reescriben sustancialmente.

### Commit de ADR — regla estricta

Cada ADR se fusiona en **su propio commit dedicado** (puede incluir el código
que lo implementa si forma parte de la misma unidad lógica, pero el mensaje
es solo del ADR y su decisión). Ese commit va **sin marca de agua de ningún
tipo**: prohibido `Generated with ...`, `Co-Authored-By`, referencias a
herramientas de IA, pies de página automáticos o cualquier otra firma
añadida. El mensaje sigue el formato:

```
ADR-NNNN: título de la decisión
```

Opcionalmente con un cuerpo en prosa que explique el *por qué*, escrito como
parte del mensaje — nunca como firma.

### Contenido mínimo exigido

1. **Contexto** — qué fuerza la decisión, con referencias a la
   especificación (sección) cuando aplique.
2. **Opciones consideradas** — al menos dos, con compromisos explícitos.
3. **Decisión** — qué se adopta y qué queda explícitamente descartado.
4. **Evidencia** — para decisiones de rendimiento o memoria: mediciones
   reproducibles (metodología de la sección 5 del laboratorio). Si la
   decisión es provisional a falta de datos, decirlo y anotar qué
   experimento la resolverá.
5. **Consecuencias** — qué se vuelve más fácil, más difícil o imposible.

### Decisiones abiertas que la especificación exige resolver por ADR

(sección 24 del documento v4.0 — tachar aquí solo cuando exista el ADR)

- [x] ISA virtual definitiva (pila vs. registros vs. acumulador) — Fase 1 (`ADR-0007`).
- [x] Referencias de heap: handles indexados vs. punteros comprimidos (`ADR-0006`).
- [x] Codificación interna de strings (UTF-8, UTF-16, ropes, compartición) (`ADR-0008`).
- [x] Backend AOT: Cranelift vs. LLVM — Fase 6 (`ADR-0034`).
- [x] Política de evolución del GC (`ADR-0009`).
- [x] Alcance exacto de `Intl` (`ADR-0023`).
- [x] Formato binario de `.nbc` y su política de versionado (`ADR-0011`).
- [x] Versionado de la ABI C (`libnegu`) (`ADR-0017`).

## 5. Roadmap y puertas de fase

Fases de la especificación (sección 23). **No se inicia una fase sin cerrar
la puerta de salida de la anterior:**

| Fase | Entregable de salida |
|------|----------------------|
| 0 | Laboratorio comparativo reproducible (QuickJS-ng, Hermes, referencias fijadas) |
| 1 | Tres prototipos de VM + Compact64; decisión de ISA basada en datos |
| 2 | Heap, GC mark-and-sweep preciso, shapes, strings, builtins base, OOM |
| 3 | Frontend completo, `.nbc` verificable, closures, excepciones, Test262 inicial |
| 4 | ABI C estable, CLI completo, soporte P0 (Linux/Windows/macOS) |
| 5+ | Conformidad moderna, T1 adaptativo, SDK multi-lenguaje |

**Regla estricta de la especificación:** no iniciar T3 (optimizing JIT) sin
semántica T0/T1 estable y evidencia empírica de necesidad. T0 (intérprete)
es la semántica de referencia y oráculo de todas las pruebas diferenciales.

## 6. Verificación obligatoria antes de cada commit

### Protección de los recursos del equipo

- Ejecutar una sola carga pesada a la vez, incluidos compilación, Test262,
  AOT y laboratorio. Separar los perfiles y evitar procesos en paralelo.
- En Linux con systemd usar `scripts/limit-load.sh programa argumentos...`.
  Aplica a todo el grupo una cuota del 75 % de **un núcleo**, prioridad
  nice 15, presión de memoria a 2 GiB, máximo 3 GiB, sin swap y un trabajador.
  Respetar estos límites también en comandos que especifican sus propios jobs.
- Esperar seis segundos con CPU global al 70 % o menos antes de arrancar.
  Comprobar CPU y RAM antes y durante la ejecución con `free -h`,
  `systemctl --user show negu-load.scope -p MemoryCurrent -p CPUUsageNSec`
  y la carga del sistema. Con menos del 20 % de RAM disponible o menos de
  4 GiB, o si la CPU global se mantiene sobre el 85 %, detener la carga
  propia y esperar a recuperar margen. Investigar OOM antes de reintentar.
  Sin systemd, aplicar límites equivalentes o aplazar la carga.
- Registrar las restricciones al medir. No comparar tiempos obtenidos con
  cuotas distintas ni quitar límites sin autorización del usuario.

Ejecutar desde la raíz y en este orden; todo debe pasar:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown
cargo build --workspace
```

Reglas adicionales:

- Toda corrección de bug empieza con un test que falla y demuestra el bug.
- Todo cambio que afecte a rendimiento o memoria incluye medición
  antes/después en `benchmarks/results/` o justificación de por qué no aplica.
- El núcleo `no_std` se verifica también para `wasm32-unknown-unknown`
  porque es el target más restrictivo instalado; no implica soporte WASI.

## 7. Disciplina de medición (laboratorio)

Cuando el laboratorio exista, toda cifra publicable cumple el protocolo de la
sección 21 de la especificación:

- Commit exacto, versión de `rustc`/clang/msvc, flags de optimización, CPU,
  SO y carga de trabajo, publicados junto al resultado.
- Mediana, dispersión, p95/p99 y datos crudos; nunca una sola media.
- Fuente contra fuente y precompilado contra precompilado; nunca mezclar
  arquitecturas en una cifra agregada.
- Tamaño de biblioteca estática/dinámica, binario CLI y artefactos de
  bytecode se reportan por separado.

## 8. Convenciones de código

- **Idioma:** identificadores de código en inglés; documentación, mensajes
  de usuario y ADRs en español (la especificación es en español).
- **Errores:** un enum de error por crate, sin `unwrap`/`expect` en código
  de biblioteca; `panic!` solo por invariantes internos imposibles. En la
  frontera FFI, todo pánico se captura (`catch_unwind`) — nunca cruza la ABI.
- **Comentarios:** solo para el *por qué* no evidente (invariantes de
  memoria, semántica ECMA-262 concreta, compromisos de seguridad). Nunca
  para narrar lo que el código ya dice.
- **Nombres:** crates con prefijo `negu-`; símbolos de la futura ABI C con
  prefijo `negu_`; punteros opacos `NeguEngine*`, `NeguContext*`, `NeguValue`.
- **Compacto y sin ruido:** colapsar ramas duplicadas, evitar anidación
  innecesaria, reutilizar abstracciones existentes antes de crear nuevas.

## 9. Prohibiciones explícitas

- Incorporar DOM, APIs de Node.js, fs, sockets o el reconciler de Elur al
  motor. El acoplamiento a Elur Universal va en adaptadores externos.
- Exponer direcciones físicas fijas de objetos del heap a través de FFI.
- Serializar bytecode sin pasar por el verificador en el lado del cargador.
- Compartir objetos JS mutables entre instancias sin protocolo explícito
  de serialización o transferencia.
- Afirmar conformidad ECMAScript citando pruebas unitarias: la conformidad
  se mide exclusivamente con Test262 desglosado por característica.
- Activar `negu-jit` o `negu-aot` en un perfil por defecto.
- Modificar los archivos bajo `docs/adr/` ya aceptados, salvo para marcar
  su estado como reemplazado.

## 10. Definición de "terminado" para una funcionalidad

Una funcionalidad solo se considera completa cuando cumple **todo**:

1. ADR aceptado en `docs/adr/` (si introduce decisión, formato o feature).
2. Implementación con pruebas que fallarían sin ella.
3. Los cinco comandos de la sección 6 pasan.
4. Si toca el núcleo: verificación `no_std` incluida.
5. Si afecta a rendimiento/memoria/tamaño: medición documentada.
6. README y sección 2 de este archivo actualizados si cambia lo visible.
7. Ninguna afirmación sin evidencia añadida a la documentación.

## 11. Git

- Commits pequeños y atómicos; mensaje enfocado en el *por qué*, en español.
- **Ningún commit lleva marca de agua**: prohibido `Generated with ...`,
  `Co-Authored-By`, menciones a herramientas de IA o firmas automáticas.
  La autoría técnica la registra el propio ADR, no el pie del commit.
  (Ver sección 4 para el formato estricto de los commits de ADR.)
- No hacer push salvo petición explícita del usuario.
- No reescribir historia publicada ni usar force-push.
- `target/` y `benchmarks/results/` están ignorados; los datos crudos de
  mediciones citadas en ADRs se archivan fuera del repo o en artefactos,
  nunca en git.
