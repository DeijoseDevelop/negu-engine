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
![ABI C](https://img.shields.io/badge/ABI_C-1.1.0-546e7a)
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
| **Seguridad de memoria aislada** | `unsafe_code = "deny"` a nivel de workspace; el único bloque con `unsafe` permitido vive en la frontera C ([`crates/negu-ffi/src/abi.rs`](crates/negu-ffi/src/abi.rs)). |
| **Compilador separable** | `negu-engine` y `negu-ffi` pueden compilarse sin `compiler` para ejecutar solo bytecode `.nbc` precompilado y verificado. |
| **Bytecode portátil y verificado** | Contenedor `.nbc` v1.2 en bytes little-endian con CRC-64/XZ, independiente del layout interno de structs de Rust y validado antes de ejecutarse. |
| **Control explícito del host** | El host gestiona el bucle de eventos (`poll_jobs`), presupuestos de instrucciones/pila/heap/jobs/módulos/ICs y cancelación asíncrona (`InterruptHandle`). |

---

## Estado actual

**Versión `0.1.0` — Fases 0 a 5 cerradas** ([`ADR-0001`](docs/adr/0001-esqueleto-inicial.md)–[`ADR-0026`](docs/adr/0026-compatibilidad-windows-macos-negu-lab.md)).

**Disponible hoy:**

- **Pipeline completo:** `Lexer → Parser/AST → HIR → Codegen → .nbc v1.2 verificable → VM de acumulador T0/T1`.
- **Lenguaje y biblioteca estándar:** ES5 + núcleo ES6+, clases/accesores, `Symbol`, `Map`, `Set`, `WeakMap`/`WeakSet` (con *ephemerons* iterativos), `BigInt`, `ArrayBuffer`/`DataView`/9 `TypedArray`, `Proxy`/`Reflect`, `RegExp` acotado, `Promise`, generadores, `async`/`await` y módulos ES con *live bindings*.
- **Internacionalización opcional:** feature aditiva `intl` (`#![no_std]`, tablas mínimas integradas para `getCanonicalLocales`, `Locale`, `NumberFormat`, `Collator` y `PluralRules`, `+26 368 B` en `release-size`).
- **Ejecución adaptativa y memoria:** VM T0 (oráculo de referencia) y T1 (ICs acotadas con `proto_epoch` y rutas rápidas `Int32`/arrays densos), `Compact64`, handles indexados, ropes iterativos y GC mark-and-sweep preciso con manejo controlado de OOM.
- **Integración embebible:** ABI C estable `libnegu` v1.1.0 (retrocompatible con v1.0.0), SDK oficial C++17 header-only RAII, SDK oficial Python 3 `ctypes`, CLI `negu` y empaquetado P0 (Linux, Windows MSVC y macOS).

**Todavía no implementado** (sin afirmar que exista):

- Backend AOT (`--target native`, Cranelift vs. LLVM) y JIT T3.
- `eval` / `new Function`, `WeakRef` / `FinalizationRegistry`, `SharedArrayBuffer` / `Atomics`.
- Campos y métodos privados de clase, `Intl` con CLDR completo y soporte de módulos ES en el harness de `negu-test262`.
- Conformidad ECMAScript completa (ver desglose transparente en [Test262](#resultados-reproducibles)).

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
  FFI["negu-ffi (libnegu / negu.h v1.1.0)"] --> ENG
  CLI["negu-cli (run, build, inspect, benchmark)"] --> ENG
  SDK["sdk/ (C++17, Python 3)"] --> FFI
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
| [`crates/negu-cli`](crates/negu-cli) | CLI `negu` (`run [--module]`, `build`, `inspect`, `benchmark`) con `FsModuleLoader`. | No |
| [`sdk/`](sdk/README.md) | SDKs oficiales C++17 header-only (`sdk/cpp/`) y Python 3 `ctypes` (`sdk/python/`). | — |
| [`platforms/`](platforms/README.md) | `pkg-config`, `CMake` (`Negu::negu`, `Negu::negu_static`) y empaquetado P0. | — |
| [`benchmarks/`](benchmarks/README.md) | Laboratorio comparativo `negu-lab` con `rss-run` y motores de referencia fijados. | — |
| [`conformance/`](conformance/README.md) | Corredor `negu-test262` (con `flags: [async]`) sobre `tc39/test262`. | — |
| [`docs/`](docs/README.md) | ADRs (`0001`–`0026`), guías técnicas y recursos visuales. | — |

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

### ABI C `1.1.0` (`libnegu` / `negu.h`)

- Retrocompatible con llamadores `1.0.0` (`NeguEngineConfigV10` validado por `struct_size` sin lectura fuera de límites).
- Expone `NEGU_VAL_BIGINT`, selección de tier (`NEGU_TIER_T0` / `NEGU_TIER_T1`), `ic_budget_bytes` y `negu_has_intl()`.
- No expone punteros físicos del heap (`NeguValue` transporta `Compact64` con handles indexados).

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

Instrucciones de compilación, pruebas y descubrimiento de `libnegu` en [`sdk/README.md`](sdk/README.md).

---

## Resultados reproducibles

> Entorno de referencia: `AMD Ryzen 7 7730U`, Linux `x86_64` (`7.0.0-56-generic`), `rustc 1.97.1`. Detalle completo, datos metodológicos y regresiones documentadas en [`ADR-0025`](docs/adr/0025-cierre-fase-5-test262-y-comparativa-t1.md).

### Conformidad `tc39/test262` (`3bdf15a6e251`)

Los directorios se ejecutan completos sin *cherry-picking*.

| Suite | Passed | Failed | Skipped | Crashed |
| --- | ---: | ---: | ---: | ---: |
| 17 dirs base — Fase 3 ([`ADR-0015`](docs/adr/0015-cierre-fase-3-test262-y-comparativa-4-motores.md)) | 3 874 | 14 442 | 12 946 | 0 |
| 17 dirs base — Fase 5 ([`ADR-0025`](docs/adr/0025-cierre-fase-5-test262-y-comparativa-t1.md)) | **6 823** | 15 281 | 9 158 | **0** |
| 30 dirs ampliados — Fase 5 ([`ADR-0025`](docs/adr/0025-cierre-fase-5-test262-y-comparativa-t1.md)) | **7 480** | 20 025 | 10 081 | **0** |

### Comparativa interna T0 vs. T1 (`.nbc`, mismo binario, 9 corridas, 2 warmup)

| Carga | T0 mediana | T1 mediana | Aceleración |
| --- | ---: | ---: | ---: |
| `closures.js` | 377.763 ms | **224.509 ms** | **1.68×** |
| `object-shapes.js` | 383.722 ms | **235.569 ms** | **1.63×** |
| `string-build.js` | 41.621 ms | **26.895 ms** | **1.55×** |
| `arithmetic-loop.js` | 5 831.246 ms | **3 814.278 ms** | **1.53×** |
| `array-ops.js` | 1 084.959 ms | **767.095 ms** | **1.41×** |
| `fibonacci.js` | 154.396 ms | **118.553 ms** | **1.30×** |

### Tamaños de artefactos (Linux `x86_64`)

| Artefacto | `release` (`panic=unwind`) | `release-size` (`panic=abort`) |
| --- | ---: | ---: |
| `negu` (CLI, `intl=off`) | 1.81 MiB | 1.00 MiB (`1 053 824 B`) |
| `negu` (CLI, `intl=on`) | — | 1.03 MiB (`1 080 192 B`, `+26 368 B`) |
| `libnegu.so` (`compiler=on`) | 1.72 MiB | 1.12 MiB |
| `libnegu.so` (`compiler=off`) | 1.22 MiB | 881.25 KiB |

### Laboratorio comparativo (`negu-lab`)

[`benchmarks/`](benchmarks/README.md) compara Negu frente a QuickJS-ng `v0.19.0`, Static Hermes (`2d30846`, rama `static_h`) y MicroQuickJS (`7dbcb77`) en modo fuente y bytecode precompilado (64/64 series, validación cruzada idéntica 8/8):

```sh
cargo build --release -p negu-lab -p negu-cli
./target/release/negu-lab setup     # clona y compila motores externos
./target/release/negu-lab measure   # guarda reportes en benchmarks/results/
```

---

## Hoja de ruta

Próximas prioridades para **Fase 6+**:

- Resolver mediante ADR la elección de **backend AOT** (`Cranelift` vs. `LLVM`, única decisión abierta en [`AGENTS.md`](AGENTS.md) §4).
- Reducir el tamaño de `ObjectKind` (encapsulando variantes frías) y hacer perezoso el *bootstrap* para recuperar arranque y RSS en `object-shapes` y `startup`.
- Ampliar conformidad Test262 (`InvalidRegisterIndex` en compilador, helpers del harness, soporte de módulos ES en `negu-test262`, `eval`/`new Function`, campos privados de clase).
- Evaluar `WeakRef`/`FinalizationRegistry`, `SharedArrayBuffer`/`Atomics` y adaptador externo opcional para `Intl` con CLDR completo.

---

## Documentación y gobernanza

- [`AGENTS.md`](AGENTS.md) — invariantes arquitectónicos, convenciones de código y disciplina obligatoria de ADRs.
- [`docs/README.md`](docs/README.md) — índice completo de decisiones (`ADR-0001`–`ADR-0026`) y guías técnicas.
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
