# `backends/negu-jit/` — Backend T2 Baseline JIT experimental

Workspace aislado de Fase 7 abierto bajo dictamen favorable condicionado por
plataforma ([`ADR-0080`](../../docs/adr/0080-dictamen-apertura-fase-7-y-piloto-t2.md))
y decisión de arquitectura [`ADR-0081`](../../docs/adr/0081-seleccion-backend-t2-y-aislamiento-negu-jit.md).

> **Estado:** investigación experimental en **Linux x86-64**. No está
> conectado a `negu-vm` ni a los perfiles Nano, Core o Full (`has_jit = false`).
> La integración opt-in (`jit-hooks`) se realiza en la etapa `O`.

## Aislamiento y seguridad

- Workspace propio (`Cargo.toml` independiente), fuera de `members` del
  workspace raíz.
- `Cargo.lock` raíz permanece con **`0` dependencias externas**.
- `unsafe_code = "deny"` a nivel de workspace. El **único** módulo con
  `#![allow(unsafe_code)]` es `crates/negu-jit/src/wx_mem.rs`, que reserva
  páginas `PROT_READ | PROT_WRITE`, copia el código validado y cambia los
  permisos a `PROT_READ | PROT_EXEC` (`W^X` estricto, nunca `RWX`).
- Backend por defecto: **`baseline-x64`** (`0` dependencias externas).
- Feature opt-in de referencia: **`cranelift-bench`** (desactivada por
  defecto; `38` crates externos cacheados en `backends/negu-jit/Cargo.lock`,
  usada únicamente para la comparativa `M2`).

## Arquitectura

| Crate | Responsabilidad | Dependencias externas | `unsafe` |
| --- | --- | :---: | :---: |
| `crates/negu-jit-mir` | Lowering incremental **por función** (`lower_function`) desde `VerifiedModule` (`.nbc` v1.2) con validación previa y reporte agregado de elegibilidad. | `0` | `0` |
| `crates/negu-jit` | Contrato `JitExecState`, límites `JitConfig`, emisor `baseline-x64`, memoria ejecutable `wx_mem`, motor aislado `JitEngine` y comparativa opcional `cranelift-bench`. | `0` (defecto) / `38` (`cranelift-bench`) | Solo `wx_mem.rs` |

### Subconjunto piloto (`M1`)

- Constantes: `LD_UNDEF`, `LD_NULL`, `LD_TRUE`, `LD_FALSE`, `LD_UNINIT`, `LDI8`,
  `LDK` (solo inlineables `Undefined`/`Null`/`Bool`/`Int32`/`Float64`).
- Locales: `LDA`, `STA`, `MOV`, `CHECK_TDZ`.
- Aritmética, bits y unarios: `ADD`, `SUB`, `MUL`, `DIV`, `REM`, `ADD_I8`,
  `SUB_I8`, `MUL_I8`, `REM_I8`, `INC`, `DEC`, `NEG`, `POS`, `BIT_AND`, `BIT_OR`,
  `BIT_XOR`, `SHL`, `SHR`, `USHR`, `BIT_NOT`, `LOG_NOT`.
- Comparaciones: `LT`, `LE`, `GT`, `GE`, `EQ`, `NE`, `STRICT_EQ`, `STRICT_NE`.
- Control de flujo y retorno: `JMP`, `JMP_FALSE`, `JMP_TRUE`, `JMP_NULLISH`,
  `LT_JMP_FALSE`, `LE_JMP_FALSE`, `GT_JMP_FALSE`, `GE_JMP_FALSE`, `RET`.

Las funciones con generadores, `async`, constructores derivados, `arguments`,
upvalues, manejadores de excepciones, constantes no inlineables, opcodes fuera
del subconjunto o tamaño/registros por encima de los límites permanecen en el
intérprete con motivo explícito (`IneligibleReason`).

### Contrato `JitExecState` (`48 B`, `#[repr(C)]`)

| Offset | Campo | Descripción |
| ---: | --- | --- |
| `0` | `regs: *mut u64` | Vector de registros virtuales de la función (`0..frame_size`). |
| `8` | `regs_len: u32` | Longitud validada de `regs`. |
| `12` | `_pad0: u32` | Relleno de alineación. |
| `16` | `acc: u64` | Acumulador `Compact64`. |
| `24` | `budget: u64` | Presupuesto restante de instrucciones. |
| `32` | `interrupt_ptr: *const AtomicBool` | Bandera opcional de interrupción cooperativa comprobada en back-edges. |
| `40` | `exit_reason: u32` | `0 = Return`, `1 = Deopt`, `2 = Interrupt`. |
| `44` | `exit_pc: u32` | PC de bytecode pendiente en salida por `Deopt`/`Interrupt`. |

### Presupuestos por defecto (`ADR-0080`)

- `enabled = false` (activación explícita por el host).
- `max_code_bytes = 2 MiB` (contabilizando páginas redondeadas).
- `max_compiled_functions = 256`.
- `max_fn_bytecode_bytes = 4 096 B`.
- `max_fn_regs = 64` (máscara `u64` de registros vivos).
- `max_metadata_bytes = 4 MiB`.

## Comandos de verificación (con `scripts/limit-load.sh`)

```sh
scripts/limit-load.sh cargo fmt --manifest-path backends/negu-jit/Cargo.toml --all --check
scripts/limit-load.sh cargo clippy --manifest-path backends/negu-jit/Cargo.toml --workspace --all-targets --offline -- -D warnings
scripts/limit-load.sh cargo test --manifest-path backends/negu-jit/Cargo.toml --workspace --offline
scripts/limit-load.sh cargo clippy --manifest-path backends/negu-jit/Cargo.toml --workspace --all-targets --features negu-jit/cranelift-bench --offline -- -D warnings
scripts/limit-load.sh cargo test --manifest-path backends/negu-jit/Cargo.toml --workspace --features negu-jit/cranelift-bench --offline
scripts/limit-load.sh cargo run --manifest-path backends/negu-jit/Cargo.toml --release --offline --example m2_compare --features negu-jit/cranelift-bench
```
