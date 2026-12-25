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
`--heap-limit`, `--stack-limit`, `--budget`), `build` (`--target bytecode`,
`--strip-debug`), `inspect` y `benchmark` (fuente vs. `.nbc`, mediana, stdev,
p95/p99, min/max, `HeapStats` y salida JSON). El host CLI inyecta
explícitamente la capacidad `print`; el núcleo no tiene capacidades implícitas.

## Componentes

- `negu-compiler` — frontend ECMAScript (`Lexer → Parser/AST → HIR → Codegen`,
  `ADR-0012`) con ES5 completo y núcleo ES6+ esencial, que emite `.nbc` v1.0.
- `negu-bytecode` — contenedor binario `.nbc` v1.0 (little-endian, CRC-64/XZ,
  prefijo `WIDE`), verificador estructural obligatorio (`VerifiedModule`) y
  desensamblador (`ADR-0007`, `ADR-0011`).
- `negu-vm` — máquina virtual de acumulador T0 sobre `Compact64`, con
  `CallFrame`s, closures (`UpvalueCell`), excepciones `try`/`catch`/`finally`,
  cola FIFO de jobs controlada por el host, cancelación asíncrona
  (`InterruptHandle`) y reentrada GC-safe (`ADR-0013`, `ADR-0016`).
- `negu-runtime` — `Compact64`, `JsString` dual Latin-1/UTF-16, `AtomTable` y
  `Shape`/`ShapeTable` (`ADR-0005`, `ADR-0008`).
- `negu-gc` — heap sobre handles indexados (`ADR-0006`), GC mark-and-sweep
  preciso e iterativo y manejo controlado de OOM (`ADR-0009`).
- `negu-builtins` — builtins base de capa 1 (`Object`, `Function`, `Array`,
  `String`, `Number`, `Math`, `Error`, `JSON`, `ADR-0010`).
- `negu-engine` — fachada pública con `compiler` opcional. Comprobar núcleo
  `no_std` + `alloc` sin compilador con:
  `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`.
- `negu-ffi` — ABI C estable `libnegu` (`crates/negu-ffi/include/negu.h`,
  SemVer ABI `1.0.0`, `cdylib`/`staticlib`/`rlib`, afinidad estricta de hilo y
  `catch_unwind`, `ADR-0017`). Feature `compiler` opcional.
- `negu-cli` — binario CLI (`run`, `build`, `inspect`, `benchmark`, `ADR-0018`).
- `conformance/test262-runner` — corredor `negu-test262` sobre
  `conformance/test262.toml` (línea base real en `tc39/test262` `3bdf15a6e251`:
  `3874 passed / 14442 failed / 12946 skipped / 0 crashed`; ver `ADR-0015`).
  No se afirma conformidad ECMAScript completa.
- `platforms/` — integración `pkg-config`, `CMake` (`Negu::negu`,
  `Negu::negu_static`) y scripts de empaquetado P0 Linux/Windows/macOS
  (`ADR-0019`).

## Tamaños y huella multi-instancia (Linux x86_64, `rustc 1.97.1`)

Mediciones reproducibles archivadas en `benchmarks/results/` (detalle completo
en [`ADR-0018`](docs/adr/0018-cli-benchmark-perfiles-y-multi-instancia.md)):

| Artefacto / Caso | Perfil / Modo | Valor medido |
|---|---|---:|
| `negu` | `release` / `release-size` | 1.29 MiB / 738.6 KiB |
| `libnegu.so` (con `compiler`) | `release` / `release-size` | 1.24 MiB / 831.2 KiB |
| `libnegu.so` (sin `compiler`) | `release` / `release-size` | 835.7 KiB / 601.4 KiB |
| `app-bundle.nbc` | debug / `--strip-debug` | 89.3 KiB / 69.2 KiB |
| 1 000 `VmContext` vacíos | `rss-run` (`empty`) | 60.4 MiB (59.2 KiB/inst) |
| 1 000 `VmContext` (`app-bundle.js`) | `rss-run` (`shared`) | 383.6 MiB (387.5 KiB/inst) |

## Empaquetado P0 y consumo desde C

```sh
cargo build --release -p negu-cli -p negu-ffi
./platforms/dist/package.sh target/release dist/
```

Ver `platforms/README.md` para `pkg-config`, `CMake` y Windows (`package.ps1`).
Los binarios distribuibles de `libnegu` se compilan con `release`
(`panic = "unwind"`) para preservar `catch_unwind` → `NEGU_ERR_PANIC`.

## Laboratorio comparativo

`benchmarks/` contiene `negu-lab` (`ADR-0002`, `ADR-0003`, `ADR-0004`) con
QuickJS-ng v0.19.0, Static Hermes (`2d30846`, rama `static_h`), MicroQuickJS
(`7dbcb77`) y Negu T0 (fuente y `.nbc`):

```sh
cargo build --release -p negu-lab -p negu-cli
./target/release/negu-lab setup     # clona y compila motores externos
./target/release/negu-lab measure   # escribe results/<fecha>_<host>/
```

Detalles en `benchmarks/README.md`.

## Siguiente hito

Fase 5+: conformidad moderna (`RegExp`, `Promise`, `Map`/`Set`, `BigInt`,
`Proxy`, `Intl`, `async`/`await`, generadores, módulos ES en runtime), T1
adaptativo y SDKs multi-lenguaje sobre `libnegu`. Las decisiones vigentes están
en `docs/adr/` (`ADR-0001`–`ADR-0019`).
