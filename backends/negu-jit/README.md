# `backends/negu-jit/` — Backend T2 Baseline JIT experimental

Workspace aislado de Fase 7 abierto bajo dictamen favorable condicionado por
plataforma ([`ADR-0080`](../../docs/adr/0080-dictamen-apertura-fase-7-y-piloto-t2.md))
y decisión de arquitectura [`ADR-0081`](../../docs/adr/0081-seleccion-backend-t2-y-aislamiento-negu-jit.md).

> **Estado:** investigación experimental en **Linux x86-64 y ARM64**. Véase [ADR-0090](../../docs/adr/0090-emisor-baseline-linux-arm64.md). La prueba aislada usa `jit-hooks` para reanudar en T0.
> Nano, Core y Full mantienen `has_jit = false`.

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

## Validación del piloto N y O

Base `2f25cf13b9d6f5934df21c7d8d38e4d7256a5b89` con cambios locales del 2026-12-28. Linux Mint 27, kernel 7.0.0-56-generic, proceso x86-64, AMD Ryzen 7 7730U, rustc 1.97.1. Perfil de pruebas sin optimización, un trabajador, cuota del 75 % de un núcleo, límite alto de 2 GiB, máximo 3 GiB y sin swap.

El [piloto AO](../../benchmarks/al-ao.md#ao-performance) incorpora
`retire(id)`, que invalida una generación y conserva las demás. Al volver
del código nativo, un fallo de guarda puede reanudar el PC pendiente aunque
se haya liberado su página. El ejemplo `ab2_coverage` instala mediante
`set_leaf_hook` un adaptador para las rutas rápidas de llamadas síncronas
del mismo módulo. Los contadores de cuota y los tiempos instrumentados
de ejecución se publican por separado.

El piloto usa `JitConfig::enabled` explícito. `compile_or_fallback` permite interpretar la misma imagen al rechazar la entrada. `require_native_entry` distingue la ausencia de ejecución nativa desde la creación del motor. `retire_all` invalida identificadores y restablece la admisión. Los contadores históricos permanecen disponibles.

- [Publicación](crates/negu-jit/src/wx_mem.rs). Observación de RW y RX en Linux, errores parciales inyectados, comprobación de desaparición del mapeo y denegación simulada con tres ejecuciones interpretadas y un intento de compilación.
- [Presión](crates/negu-jit/tests/pilot_m.rs). 128 ciclos con una función permitida, una segunda solicitud rechazada por ciclo y cero bytes de código y metadatos registrados tras cada retirada. Se comprueban además identificadores retirados y ajenos.
- [Reanudación](crates/negu-jit/tests/transition.rs). El adaptador de prueba captura una hoja en T0 y fuerza T2. Comprueba retorno, coerción, desbordamiento, NaN, ambos infinitos, cero negativo, excepciones, agotamiento del heap del llamador, cancelación en un retroceso y efectos en finally. Compara valores y presupuesto con T0 y T1. El GC se fuerza antes y después de la hoja. No hay promoción automática.

Reproducir desde la raíz del repositorio con los comandos anteriores y, para ver la contabilidad de sumLoop, ejecutar el siguiente control.

```sh
scripts/limit-load.sh cargo test --manifest-path backends/negu-jit/Cargo.toml --offline --test pilot_m publication_pressure -- --nocapture
```

En sumLoop se registraron 21 posiciones, 6 puntos seguros, 4 096 B de páginas y una cota temporal de 100 568 B. La fórmula anterior contabilizaba 312 B de mapas. La nueva contabiliza 744 B con la entrada y las capacidades reservadas. Son dos definiciones contables sobre la misma función, sin inferencia sobre RSS o latencia. El límite temporal predeterminado de baseline es 16 MiB más 8 KiB.

### Matriz provisional

Esta tabla histórica corresponde a la base anterior. El [estado actual](../../docs/performance.md) se mantiene por separado. El rendimiento de estos cambios está pendiente en las seis. El ensayo de Linux no autoriza la distribución de Performance.

| Destino | Construcción y prueba | Próxima evidencia |
|---|---|---|
| Linux x86-64 | Piloto nativo, controles N y O en hojas | Medir P |
| Linux ARM64 | Pendiente | Emisor AArch64, permisos y coherencia de caché en hardware |
| Windows x86-64 | Comprobación cruzada con emisor excluido | ABI MSVC, permisos y ejecución local |
| Windows ARM64 | Pendiente | Emisor y ejecución ARM64 en Windows |
| macOS ARM64 | Pendiente | Firma, autorización y protección de escritura |
| macOS x86-64 | Pendiente | Ejecución Intel y denegación de permisos |

Las cinco filas restantes requieren ejecutores nativos. Se conserva la ruta interpretada. Véanse [ADR-0082](../../docs/adr/0082-publicacion-y-retirada-t2.md) y [ADR-0083](../../docs/adr/0083-reanudacion-hojas-t2.md), ambos propuestos.

## Diferencial de presupuesto

En la base `3a1e31f` con los cambios de [ADR-0084](../../docs/adr/0084-presupuesto-aot-por-pc.md), el piloto de Linux x86-64 compara 11 imágenes, cada una con idénticos bytes para T0, T1, T2 forzado y AOT LLVM y Cranelift. Las 22 ejecuciones AOT coinciden en salida, orden de efectos y cuota. Cada una agota el presupuesto al quitar una instrucción. La evidencia local de esta corrida está en `benchmarks/results/o5-1798467024809006594/results.tsv`. En la imagen con dos llamadas, solo la primera pasa por la captura T2. La entrada de cadena se fuerza por separado en su propia imagen.

La [inyección de salidas](crates/negu-jit/src/safepoints.rs) solo se compila en pruebas. T0 visitó cinco de los seis puntos emitidos del bucle de suma. En cada uno se materializó el estado antes de la operación y se forzó GC, seguido de reanudación o cancelación. Las llamadas y asignaciones de heap se mantienen interpretadas. La hoja consulta la bandera en cada retroceso tomado. Entre dos controles o hasta salir, el PC solo avanza y el límite es el número de instrucciones de la función, a lo sumo 4 096 con la configuración predeterminada. La prueba de cancelación consumió seis instrucciones hasta el primer retroceso. Es un límite en instrucciones, independiente del tiempo de pared.

Desde la raíz, cada comando se ejecuta por separado.

```sh
scripts/limit-load.sh cargo build --offline --release --manifest-path backends/negu-aot/Cargo.toml
scripts/limit-load.sh cargo test --offline --manifest-path backends/negu-jit/Cargo.toml -p negu-jit --lib safepoints -- --nocapture
scripts/limit-load.sh cargo test --offline --manifest-path backends/negu-jit/Cargo.toml --test transition -- --include-ignored --nocapture
```

## Promoción experimental por entrada

El [barrido de P1 y P2](../../docs/adr/0086-promocion-por-entrada.md) opera sobre una función por instancia. Compara el resultado y la cuota con T0 en cada llamada. La columna first_native usa cero para ausencia de entrada. Las columnas de bytes incluyen código y metadatos contabilizados. El ejemplo conserva la configuración experimental en su propio proceso.

```sh
scripts/limit-load.sh cargo test --offline --manifest-path backends/negu-jit/Cargo.toml --example promotion
scripts/limit-load.sh cargo run --release --offline --manifest-path backends/negu-jit/Cargo.toml --example promotion
```

El ejemplo cost comparte la política de promoción y ensaya la entrada del host por jit-hooks. Véanse la [receta de P3 y P4](../../benchmarks/README.md#coste-y-amortización-de-t2) y las [curvas](../../benchmarks/p-cost-linux-x64.md).
