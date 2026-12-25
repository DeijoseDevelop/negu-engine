# ADR-0033: Prototipos AOT Cranelift y LLVM sobre MIR común y pruebas diferenciales

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 6 (AOT nativo — prototipos comparativos)
- **Especificación v4.0:** secciones 06, 07, 08, 12, 20, 21 y 24

## Contexto

Sobre el contrato de runtime compartido y el CFG común definidos en
`ADR-0032` (`negu-aot-mir` + `negu-aot-rt`), la Fase 6 requiere construir dos
prototipos funcionales equivalentes —**Cranelift** y **LLVM**— antes de tomar
la decisión definitiva de backend AOT (`AGENTS.md` §4). Ambos deben preservar
la semántica exacta de ECMAScript (`-0.0`, overflow `Int32 → f64`, `NaN`,
`try`/`catch`, `Proxy`, closures, `Array.prototype.sort`, límites de pila y
presupuesto, y fallback automático al intérprete para generadores, `async`,
`eval` y `finally`).

## Opciones consideradas

### Opción A: Cranelift `0.138.2` en proceso y LLVM IR textual (`.ll`) + `clang` sobre el mismo MIR (adoptada)

- **`backend_cranelift.rs`** (detrás de la feature `cranelift` de
  `backends/negu-aot/crates/negu-aot`): emite archivos objeto `.o` en memoria
  vía `cranelift-object` (versión `=0.138.2`, MSRV `1.97.0`, compatible con
  `rustc 1.97.1`; `0.139.x` exigía `rustc 1.98.0`).
- **`backend_llvm.rs`** (cero dependencias externas en Rust): emite LLVM IR
  textual verificable (`.ll`) con `@llvm.{sadd,ssub,smul}.with.overflow.i32`,
  anotaciones `cold` en llamadas lentas y triple del host detectado con
  `clang -dumpmachine`, y compila a `.o` invocando `clang -O<nivel>`.
- Ambos comparten exactamente las mismas rutas rápidas inline `Int32` (con
  guardas para `-0.0` en `MUL`/`DIV`/`REM`/`NEG`, `i32::MIN`, `USHR` fuera de
  `i32` y overflow a `f64`), verificación de verdad rápida para saltos,
  contabilización de presupuesto en back-edges, enraizamiento GC vía `AotFrame`
  en pila nativa, embebido de `.nbc` y tabla `NEGU_AOT_FNS`.
- Además se añaden fast paths seguros en `crates/negu-vm/src/aot.rs` para
  evitar construir `Runner` en `store_global`/`set_prop` (vía `Tier1State` IC),
  lectura `.length` de `Array`/`String` y `set_elem` denso en rango.

### Opción B: enlazar `libLLVM` C++ con `llvm-sys` / `inkwell`

- Descartada para el prototipo por la fragilidad de acoplar la compilación a
  una versión exacta de headers/bibliotecas `libLLVM` por plataforma, mientras
  `clang` (`21.0.0` en el host) ya acepta LLVM IR textual con `-x ir` y cero
  dependencias de Cargo.

## Decisión

Se adopta la **Opción A** como prototipos comparables de Fase 6 (la elección
del backend por defecto se resuelve empíricamente en `ADR-0034`).

Durante la validación diferencial se detectaron y corrigieron dos divergencias
reales en `closures` antes de dar por bueno el prototipo:

1. `op::MAKE_CELL` envuelve `acc` (no `regs[r]`) en la celda `Upvalue` y guarda
   el handle resultante en `regs[r]` (`crates/negu-vm/src/lib.rs:3065`).
2. `op::LOAD_UPVAL` y `op::STORE_UPVAL` deben soportar tanto celdas
   `ObjectKind::Upvalue` como valores capturados directamente en
   `FunctionData.upvalues` (`crates/negu-vm/src/lib.rs:2411`).

## Evidencia

Verificación ejecutada en Linux `x86_64` (`rustc 1.97.1`, `clang 21.0.0`):

- `cargo test --release --manifest-path backends/negu-aot/Cargo.toml --workspace`:
  - `negu-aot-mir`: `2/2 ok` (8/8 cargas `Native`, fallback en
    generadores/`async`/`finally`).
  - `differential_t0_vs_cranelift_and_llvm_all_workloads`: **8/8 ok** (`startup`,
    `fibonacci`, `arithmetic-loop`, `string-build`, `array-ops`,
    `object-shapes`, `closures`, `app-bundle`) con salida idéntica entre
    **Negu T0**, **AOT-Cranelift** y **AOT-LLVM (`-O2`)**.
  - `differential_edge_cases_and_interpreter_fallback`: **6/6 ok** (`-0.0`,
    overflow `i32`, `NaN`, `Infinity`, `Proxy`, `try`/`catch`, closures,
    `Array.prototype.sort`, fallback `function*`/`async`/`eval`/`finally`,
    `StackOverflow` y `BudgetExceeded` no capturable).
- `cargo check --manifest-path backends/negu-aot/Cargo.toml -p negu-aot --no-default-features`:
  en verde (modo solo LLVM, cero dependencias externas de Rust).
- `cargo fmt` y `cargo clippy -D warnings` en verde en ambos workspaces.
- Los cinco comandos de `AGENTS.md` §6 en verde; `Cargo.lock` raíz mantiene
  **`0`** dependencias externas (`backends/negu-aot/Cargo.lock` aísla `45`
  crates de Cranelift).

## Consecuencias

- Ya existen dos backends AOT completos y semánticamente idénticos a T0
  listos para la medición rigurosa de `ADR-0034` (tiempo de ejecución, tiempo
  de compilación, pico RSS con `rss-run`, tamaño de `.o`/binarios/compilador y
  complejidad de dependencias).
- El workspace raíz sigue completamente libre de dependencias externas y sin
  alterar `negu`, `negu-engine` ni `libnegu` en perfiles por defecto.
