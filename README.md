# Negu Engine

Motor ECMAScript embebible escrito en Rust. El workspace sigue la sección 18
de la especificación v4.0, tiene **cero dependencias externas** y **cero
`unsafe`** (`unsafe_code = "deny"` global).

## Inicio

Con Rust estable (edición 2024) y Cargo, desde la raíz:

```sh
cargo build --workspace
cargo run -- run benchmarks/smoke.js
cargo run -- build benchmarks/workloads/closures.js --target bytecode -o /tmp/closures.nbc
cargo run -- inspect /tmp/closures.nbc
cargo run -- run /tmp/closures.nbc
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

El ejemplo `smoke.js` imprime `3`. La CLI `negu` soporta `run <archivo.js|archivo.nbc>`,
`build <archivo.js> --target bytecode [-o <salida.nbc>]` e `inspect <archivo.nbc>`.
El host CLI inyecta explícitamente la capacidad `print`; el núcleo no tiene
capacidades implícitas.

## Componentes

- `negu-compiler` — frontend ECMAScript (`Lexer → Parser/AST → HIR → Codegen`,
  `ADR-0012`) con ES5 completo y núcleo ES6+ esencial, que emite `.nbc` v1.0.
- `negu-bytecode` — contenedor binario `.nbc` v1.0 (little-endian, CRC-64/XZ,
  prefijo `WIDE`), verificador estructural obligatorio (`VerifiedModule`) y
  desensamblador (`ADR-0007`, `ADR-0011`).
- `negu-vm` — máquina virtual de acumulador T0 sobre `Compact64`, con
  `CallFrame`s, closures (`UpvalueCell`), excepciones `try`/`catch`/`finally`
  y capacidades explícitas del host (`ADR-0013`).
- `negu-runtime` — `Compact64`, `JsString` dual Latin-1/UTF-16, `AtomTable` y
  `Shape`/`ShapeTable` (`ADR-0005`, `ADR-0008`).
- `negu-gc` — heap sobre handles indexados (`ADR-0006`), GC mark-and-sweep
  preciso e iterativo y manejo controlado de OOM (`ADR-0009`).
- `negu-builtins` — builtins base de capa 1 (`Object`, `Function`, `Array`,
  `String`, `Number`, `Math`, `Error`, `JSON`, `ADR-0010`).
- `negu-engine` — fachada pública con `compiler` opcional. Comprobar núcleo
  `no_std` + `alloc` sin compilador con:
  `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`.
- `negu-cli` — binario CLI (`run`, `build`, `inspect`).
- `conformance/test262-runner` — corredor `negu-test262` sobre
  `conformance/test262.toml` (línea base real en `tc39/test262` `3bdf15a6e251`:
  `3874 passed / 14442 failed / 12946 skipped / 0 crashed`; ver `ADR-0015`).
  No se afirma conformidad ECMAScript completa.
- `negu-ffi` — reserva de frontera C (`libnegu`, Fase 4). `backends/` queda
  fuera de la compilación.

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

Fase 4: ABI C estable (`negu.h` / `libnegu`), matriz de distribución P0
(Linux/Windows/macOS) y `negu benchmark`. Las decisiones vigentes están en
`docs/adr/` (`ADR-0001`–`ADR-0014`).
