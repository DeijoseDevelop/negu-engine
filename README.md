# Negu Engine

Prototipo de motor ECMAScript embebible en Rust. El workspace sigue la
sección 18 de la especificación v4.0 y no requiere dependencias externas.

## Inicio

Con Rust estable (edición 2024) y Cargo, desde la raíz:

```sh
cargo build --workspace
cargo run -- run benchmarks/smoke.js
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

El ejemplo imprime `3`. La CLI acepta una sola expresión de enteros decimales
sin signo ni ceros iniciales, separados por `+`, con `;` final opcional
(imprimiendo `Infinity` si el literal o la suma desbordan `f64`).
No es un intérprete de JavaScript general. El presupuesto por ejecución
limita las operaciones de la VM, no la lectura del archivo ni la compilación.

## Componentes

- `negu-cli` gestiona archivos y salida. `negu-engine` ofrece `Engine::eval`
  para código fuente y `Engine::run` para programas en memoria.
- `negu-compiler` emite bytecode de acumulador en memoria (`negu-bytecode`,
  ADR-0007). No hay todavía lector, verificador ni archivos `.nbc`.
- `negu-vm` ejecuta ese bytecode de acumulador sobre valores `Compact64` de
  `negu-runtime` (ADR-0005). Para comprobar el núcleo `no_std` con `alloc`
  sin compilador, usa
  `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`.
- `negu-gc` implementa el heap administrado sobre handles indexados
  (`ADR-0006`), el GC mark-and-sweep preciso iterativo y OOM controlado
  (`ADR-0009`).
- `negu-builtins` ofrece los builtins base de capa 1 (`Object`, `Function`,
  `Array`, `String`, `Number`, `Math`, `Error`, `JSON`, `ADR-0010`) sobre
  `JsString` dual Latin-1/UTF-16 (`ADR-0008`).
- `negu-ffi` reserva la frontera C (`libnegu`, Fase 4). `backends/` queda
  fuera de la compilación.

## Laboratorio comparativo (Fase 0)

`benchmarks/` contiene `negu-lab`, el arnés de medición reproducible
(ADR-0002, ADR-0003 y ADR-0004) con QuickJS-ng v0.19.0, Static Hermes
(`2d30846`, rama `static_h`) y MicroQuickJS (`7dbcb77`) fijados en
`benchmarks/engines.toml`. Reproduce la línea base con:

```sh
cargo build --release -p negu-lab
./target/release/negu-lab setup     # clona y compila los motores (lento la 1ª vez)
./target/release/negu-lab measure   # escribe results/<fecha>_<host>/
```

Detalles en `benchmarks/README.md`. El ejemplo `smoke.js` solo comprueba
el flujo de ejecución; no mide rendimiento.

## Siguiente hito

Fase 3: frontend ECMAScript completo (`negu-compiler`), formato binario
`.nbc` verificable (`negu-bytecode`), closures, excepciones y suite inicial
de Test262. Las decisiones de Fase 1 y Fase 2 están en `ADR-0005`–`ADR-0010`.
