# `negu-aot` — Compilador nativo AOT opcional

Workspace aislado de compilación nativa Ahead-Of-Time para **Negu Engine**
(Fase 6, [`ADR-0032`](../../docs/adr/0032-contrato-runtime-aot-y-mir.md)–[`ADR-0035`](../../docs/adr/0035-cierre-fase-6-aot-y-comparativa.md)).

- **No forma parte del workspace raíz** ni se activa en ningún perfil por
  defecto: `Cargo.lock` raíz conserva **0 dependencias externas**.
- **Backend por defecto:** **LLVM IR textual + `clang`** (`ADR-0034`). El
  compilador compilado con `--no-default-features` usa **0 crates externos de
  Rust** (`1.30 MiB` en `release`).
- **Backend alternativo:** **`--backend cranelift`** (feature opcional
  `cranelift`, `cranelift-* =0.138.2`, compilación ~6× más rápida en bundles
  grandes o entornos sin `clang`).
- **Aislamiento de `unsafe`:** el único archivo con `unsafe` dentro de
  `backends/negu-aot/` es [`crates/negu-aot-rt/src/abi.rs`](crates/negu-aot-rt/src/abi.rs).

El [piloto MSVC](../../docs/adr/0095-diferencial-aot-msvc.md) requiere un entorno de desarrollo nativo de Visual Studio con Windows SDK y clang en PATH. En x86-64 y ARM64 los dos emisores usan clang para enlazar negu_aot_rt.lib. El [control de Windows](../../scripts/verify-performance.ps1) verifica la cuota exacta y el agotamiento antes de publicar results.tsv.

## Estructura

| Crate | Rol | Dependencias externas |
| --- | --- | :---: |
| `crates/negu-aot-mir` | Decodifica `.nbc` v1.2 (incl. `WIDE`) a CFG/MIR y clasifica elegibilidad nativa vs. fallback. | 0 |
| `crates/negu-aot-rt` | Runtime estático (`libnegu_aot_rt.a`), `AotFrame` en pila nativa, `GlobalIcSlot` y frontera ABI C. | 0 |
| `crates/negu-aot` | Emisor dual LLVM IR (`.ll` + `clang`) y Cranelift en proceso, enlazador y binario CLI `negu-aot`. | 0 (LLVM-only) / 45 (Cranelift) |

## Compilación y uso

```sh
# 1. Compilar el runtime estático y negu-aot (LLVM por defecto + Cranelift opcional)
cargo build --release --manifest-path backends/negu-aot/Cargo.toml

# Variante mínima LLVM-only (0 crates externos en Rust, requiere clang)
cargo build --release --manifest-path backends/negu-aot/Cargo.toml -p negu-aot --no-default-features

# 2. Compilar desde la CLI principal de Negu (descubre negu-aot automáticamente)
cargo build --release -p negu-cli
./target/release/negu build benchmarks/workloads/fibonacci.js --target native -o /tmp/fib
/tmp/fib   # 317811

# Elegir nivel de optimización o backend explícitamente
./target/release/negu build app.js --target native --backend llvm --opt 3 -o /tmp/app_llvm
./target/release/negu build app.js --target native --backend cranelift --opt 2 -o /tmp/app_cl

# O especificar la ubicación del compilador acompañante
NEGU_AOT_BIN=/ruta/a/negu-aot ./target/release/negu build entrada.nbc --target native -o /tmp/salida
```

También es posible invocar `negu-aot` directamente:

```sh
./backends/negu-aot/target/release/negu-aot build entrada.js -o /tmp/salida --backend llvm --opt 2 --emit-ir /tmp/salida.ll --emit-obj /tmp/salida.o
```

## Fallback al intérprete embebido

Las funciones que contienen construcciones aún no bajadas a código nativo
(`function*` generadores, `async function`, `finally` y opcodes no cubiertos)
se marcan como `AotEligibility::Fallback` en `negu-aot-mir` y se ejecutan de
forma transparente mediante el intérprete embebido de `negu-vm` en
`libnegu_aot_rt.a`, compartiendo heap, GC (`AotRootTracer`) y presupuesto de
instrucciones.

El [ADR-0084 propuesto](../../docs/adr/0084-presupuesto-aot-por-pc.md) ajusta el presupuesto de LLVM y Cranelift por PC ejecutado. Recompilar los ejecutables para adoptar el cambio. La [prueba de cuota exacta](../negu-jit/README.md#diferencial-de-presupuesto) requiere ambos workspaces.

## Pruebas y comparativa

```sh
# Nota: ejecutar siempre `cargo build --release` antes de `cargo test --release`
# para actualizar la staticlib `libnegu_aot_rt.a`.
cargo build --release -p negu-cli
cargo build --release --manifest-path backends/negu-aot/Cargo.toml
cargo test --release --manifest-path backends/negu-aot/Cargo.toml --workspace

# Comparativa reproducible Cranelift vs. LLVM vs. T1 @nbc (usando rss-run)
./benchmarks/experiments/aot-compare.sh
```
