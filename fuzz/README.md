# Fuzzing continuo de Negu Engine

Este paquete es independiente del workspace raíz (`[workspace]` vacío en
`fuzz/Cargo.toml`) para preservar **cero dependencias externas** en el
`Cargo.lock` principal (`AGENTS.md` §3.7).

## Objetivos

1. `fuzz_parser`: compila entradas UTF-8 arbitrarias con `negu_compiler`.
2. `fuzz_bytecode_verify`: alimenta bytes arbitrarios al verificador `.nbc`.
3. `fuzz_eval_gc`: evalúa código UTF-8 bajo presupuesto estricto y ejecuta GC.

## Ejecución (requiere `cargo-fuzz` + nightly)

```sh
cd fuzz
cargo +nightly fuzz run fuzz_parser -- -max_total_time=60
cargo +nightly fuzz run fuzz_bytecode_verify -- -max_total_time=60
cargo +nightly fuzz run fuzz_eval_gc -- -max_total_time=60
```

Para verificación determinista sin dependencias en CI/local, consultar
`crates/negu-engine/tests/fuzz_smoke.rs`.
