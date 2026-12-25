<p align="center">
  <img src="docs/assets/pako-hero.png" alt="Pako, mascota oficial de Negu Engine" width="220" />
</p>

# Negu Engine

Motor ECMAScript embebible escrito en Rust. El workspace sigue la sección 18
de la especificación v4.0, tiene **cero dependencias externas** y mantiene
`unsafe_code = "deny"` global (con `unsafe` confinado exclusivamente a la
frontera ABI C en `crates/negu-ffi/src/abi.rs`).

## Inicio

Con Rust estable (edición 2024) y Cargo, desde la raíz:

```sh
cargo build --workspace
cargo run -- run benchmarks/smoke.js --budget 10000 --heap-limit 16M
cargo run -- build benchmarks/workloads/closures.js --target bytecode --strip-debug -o /tmp/closures.nbc
cargo run -- inspect /tmp/closures.nbc
cargo run -- run /tmp/closures.nbc
cargo run --release -- benchmark benchmarks/workloads/closures.js --runs 15 --warmup 3 --json /tmp/bench.json
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

El ejemplo `smoke.js` imprime `3`. La CLI `negu` soporta `run` (con
`--module`, `--tier t0|t1`, `--heap-limit`, `--stack-limit`, `--budget`),
`build` (`--target bytecode`, `--strip-debug`), `inspect` y `benchmark` (fuente
vs. `.nbc`, `--tier t0|t1`, mediana, stdev, p95/p99, min/max, `HeapStats` y
salida JSON). El host CLI inyecta explícitamente la capacidad `print` y
`FsModuleLoader` para `.mjs`/`--module`; el núcleo no tiene capacidades
implícitas.

## Componentes

- `negu-compiler` — frontend ECMAScript (`Lexer → Parser/AST → HIR → Codegen`,
  `ADR-0012`, `ADR-0021`–`ADR-0023`) con ES5 completo, clases/accesores,
  `BigInt`, `RegExp`, generadores, `async`/`await` y módulos ES, emitiendo
  `.nbc` v1.2.
- `negu-bytecode` — contenedor binario `.nbc` v1.2 (compatible con v1.0/v1.1,
  little-endian, CRC-64/XZ, prefijo `WIDE`, `SectionKind::Modules`),
  verificador estructural obligatorio (`VerifiedModule`) y desensamblador
  (`ADR-0007`, `ADR-0011`, `ADR-0022`, `ADR-0023`).
- `negu-vm` — máquina virtual de acumulador T0/T1 adaptativo (ICs acotadas con
  `proto_epoch`, rutas rápidas `Int32`/arrays densos, `ADR-0020`) sobre
  `Compact64`, closures (`UpvalueCell`), excepciones `try`/`catch`/`finally`,
  `Promise`/generadores/`async`/`await`/módulos ES con *live bindings*, cola
  FIFO de jobs controlada por el host, cancelación asíncrona
  (`InterruptHandle`) y reentrada GC-safe (`ADR-0013`, `ADR-0016`, `ADR-0023`).
- `negu-runtime` — `Compact64` (incl. `TAG_BIGINT`), `JsBigInt`, `JsString`
  dual Latin-1/UTF-16, `AtomTable` y `Shape`/`ShapeTable` (`ADR-0005`,
  `ADR-0008`, `ADR-0022`).
- `negu-gc` — heap sobre handles indexados (`ADR-0006`), ropes iterativos
  (`ADR-0020`), GC mark-and-sweep preciso e iterativo con *ephemerons*
  (`ADR-0022`) y manejo controlado de OOM (`ADR-0009`).
- `negu-builtins` — builtins de capa 1 y capa 2 (`Object`, `Function`,
  `Array`, `String`, `Number`, `Boolean`, `Math`, `Error`, `JSON`, `Symbol`,
  `Map`, `Set`, `WeakMap`, `WeakSet`, `BigInt`, `ArrayBuffer`, `DataView`, 9
  `TypedArray`, `Proxy`, `Reflect`, `RegExp` acotado, `Promise`) y feature
  aditiva opcional `intl` (`#![no_std]`, tablas mínimas integradas,
  `ADR-0021`–`ADR-0023`).
- `negu-engine` — fachada pública con features aditivas `compiler` e `intl`.
  Comprobar núcleo `no_std` + `alloc` sin compilador con:
  `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`.
- `negu-ffi` — ABI C estable `libnegu` (`crates/negu-ffi/include/negu.h`,
  SemVer ABI `1.1.0` retrocompatible con `1.0.0`, `cdylib`/`staticlib`/`rlib`,
  `NEGU_VAL_BIGINT`, `negu_has_intl`, afinidad estricta de hilo y
  `catch_unwind`, `ADR-0017`, `ADR-0024`). Features `compiler` e `intl`
  opcionales.
- `sdk/` — SDK oficial C++17 header-only RAII (`sdk/cpp/`) y SDK oficial
  Python 3 `ctypes` sin dependencias (`sdk/python/`) (`ADR-0024`).
- `negu-cli` — binario CLI (`run`, `build`, `inspect`, `benchmark`, `ADR-0018`).
- `conformance/test262-runner` — corredor `negu-test262` (con `flags: [async]`)
  sobre `conformance/test262.toml` (`tc39/test262` `3bdf15a6e251`: **`6823
  passed / 15281 failed / 9158 skipped / 0 crashed`** en los 17 dirs base y
  **`7480 passed / 20025 failed / 10081 skipped / 0 crashed`** en 30 dirs
  ampliados; ver `ADR-0025`). No se afirma conformidad ECMAScript completa.
- `platforms/` — integración `pkg-config`, `CMake` (`Negu::negu`,
  `Negu::negu_static`) y scripts de empaquetado P0 Linux/Windows/macOS
  (`ADR-0019`).

## Tamaños (Linux x86_64, `rustc 1.97.1`, Fase 5)

Mediciones reproducibles (detalle completo en
[`ADR-0025`](docs/adr/0025-cierre-fase-5-test262-y-comparativa-t1.md)):

| Artefacto | `release` (`panic=unwind`) | `release-size` (`panic=abort`) |
|---|---:|---:|
| `negu` (`intl=off`) | 1.81 MiB | 1.00 MiB (`1 053 824 B`) |
| `negu` (`intl=on`) | — | 1.03 MiB (`1 080 192 B`, `+26 368 B`) |
| `libnegu.so` (`compiler=on`) | 1.72 MiB | 1.12 MiB |
| `libnegu.so` (`compiler=off`) | 1.22 MiB | 881.25 KiB |

## Empaquetado P0 y consumo desde C / C++17 / Python 3

```sh
cargo build --release -p negu-cli -p negu-ffi
./platforms/dist/package.sh target/release dist/
```

Ver `platforms/README.md` y `sdk/README.md` para `pkg-config`, `CMake`, C++17,
Python 3 y Windows (`package.ps1`). Los binarios distribuibles de `libnegu` se
compilan con `release` (`panic = "unwind"`) para preservar `catch_unwind` →
`NEGU_ERR_PANIC`.

## Laboratorio comparativo

`benchmarks/` contiene `negu-lab` (`ADR-0002`, `ADR-0003`, `ADR-0004`) con
QuickJS-ng v0.19.0, Static Hermes (`2d30846`, rama `static_h`), MicroQuickJS
(`7dbcb77`) y Negu (fuente y `.nbc`, 8/8 validación cruzada idéntica en
64/64 series):

```sh
cargo build --release -p negu-lab -p negu-cli
./target/release/negu-lab setup     # clona y compila motores externos
./target/release/negu-lab measure   # escribe results/<fecha>_<host>/
```

Detalles en `benchmarks/README.md`.

## Siguiente hito

Fase 6+: backend AOT (`Cranelift` vs. `LLVM`, decisión abierta en `AGENTS.md`
§4), reducción del tamaño de `ObjectKind` y bootstrap perezoso para mejorar
arranque/RSS, `Intl` CLDR completo (opcional externo si hace falta),
`WeakRef`/`FinalizationRegistry`, `SharedArrayBuffer`/`Atomics`, campos
privados de clase y `eval`/`new Function`. Las decisiones vigentes están en
`docs/adr/` (`ADR-0001`–`ADR-0025`).

## Mascota

**Pako** es la mascota oficial de Negu Engine: un pangolín de placas
modulares con emblema hexagonal de cobre, como símbolo de modularidad,
seguridad de memoria y portabilidad.

| Versión 2D (`1024×1024`, RGBA) | Versión 3D hero (`1024×1024`, RGBA) |
| :---: | :---: |
| <img src="docs/assets/pako.png" alt="Pako 2D" width="160" /> | <img src="docs/assets/pako-hero.png" alt="Pako 3D" width="160" /> |
| [`docs/assets/pako.png`](docs/assets/pako.png) | [`docs/assets/pako-hero.png`](docs/assets/pako-hero.png) |
