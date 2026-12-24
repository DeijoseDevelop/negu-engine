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
- `negu-compiler` produce la representación provisional de `negu-bytecode`.
  No hay todavía lector, verificador ni archivos `.nbc`.
- `negu-vm` ejecuta el programa con valores de `negu-runtime`. Para comprobar
  el núcleo `no_std` con `alloc` sin compilador, usa
  `cargo check -p negu-engine --no-default-features`.
- `negu-gc`, `negu-builtins` y `negu-ffi` reservan los límites de módulos
  futuros. `backends/` queda fuera de la compilación.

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

Fase 1: prototipos de VM de pila, registros y acumulador más la
representación Compact64, con decisión de ISA basada en datos medidos
con el laboratorio (ADR pendiente).
