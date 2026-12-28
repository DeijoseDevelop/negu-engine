# ADR-0081: Selección de backend T2 y aislamiento de `backends/negu-jit/`

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 7 (Etapa M)
- **Especificación v4.0:** §07, §10, §11, §21, §23, §24

## Contexto

El dictamen favorable condicionado por plataforma de [`ADR-0080`](0080-dictamen-apertura-fase-7-y-piloto-t2.md)
autorizó abrir la investigación experimental de Fase 7 (`M`–`Q`) en **Linux
x86-64** dentro del directorio aislado `backends/negu-jit/`, manteniendo
`has_jit = false` en los perfiles Nano, Core y Full y sin añadir dependencias
externas al workspace raíz.

La etapa `M` (`M1`–`M4`) exige:

1. Definir el subconjunto piloto de compilación por función con validación
   previa y reporte de motivos y porcentaje de elegibilidad (`M1`).
2. Comparar empíricamente Cranelift en proceso frente a una alternativa
   baseline reducida, manteniendo T1 como control (`M2`).
3. Separar la construcción de MIR/CFG, relación PC–operación y costes del
   recorrido de todo el módulo usado por AOT (`M3`).
4. Fijar la frontera de aislamiento, dependencias, operaciones nativas
   imprescindibles y límites por instancia (`M4`).

## Opciones consideradas

### Opción A: Emisor propio `baseline-x64` sin dependencias externas

- Emisor de una sola pasada sobre x86-64 System V ABI dentro del workspace
  aislado `backends/negu-jit/`, compartiendo la MIR por función `negu-jit-mir`
  con pines fijos en registros *callee-saved* (`rbx` estado, `rbp` registros
  virtuales, `r12` acumulador, `r13` presupuesto, `r14` `TAG_INT32`) y stubs
  fríos compartidos para `Deopt`/`Interrupt`.
- **Ventajas:** `0` dependencias externas, latencia de compilación de pocos
  microsegundos, huella binaria mínima, control 1:1 de PC, presupuesto por
  instrucción y futuro trazado de raíces/deopt en la etapa `O`.
- **Compromiso:** requiere mantener un emisor por arquitectura (x86-64 en `N`–`P`
  y AArch64 en `Q`) en lugar de delegarlo a un generador general.

### Opción B: `cranelift-codegen` + `cranelift-frontend` en proceso (`cranelift-bench`)

- Compila la misma `JitMirFunction` hacia bytes crudos de código máquina sin
  relocalizaciones usando `cranelift-codegen =0.138.2` y
  `cranelift-frontend =0.138.2`.
- **Ventajas:** reutiliza backends de múltiples arquitecturas ya implementados.
- **Compromiso:** incorpora `38` paquetes externos en `backends/negu-jit/Cargo.lock`,
  multiplica la huella binaria (`+4.49 MiB` en `release` stripped, `+1.84 MiB`
  en `release-size`), añade decenas de veces más latencia de compilación por
  función y exige mayor complejidad para alinear puntos seguros y metadatos de
  raíces con T0/T1.

### Opción C: Reutilizar el pipeline AOT LLVM/objeto

- Descartada para T2 en proceso: está diseñada para compilar módulos completos
  a archivos `.o` enlazados en disco con tablas estáticas (`negu-aot-rt`), no
  para emitir y retirar funciones dinámicamente con baja latencia ni para
  reconstruir marcos interpretados tras un fallo de guarda.

## Decisión

Se adopta la **Opción A (`baseline-x64`)** como backend primario de T2 en el
workspace opcional aislado `backends/negu-jit/`:

- **`cranelift-bench` se conserva únicamente como feature opt-in de referencia**
  (desactivada por defecto) para reproducir la comparativa `M2`; no entra en el
  perfil por defecto de `negu-jit` ni en el workspace raíz.
- **Workspace raíz intacto:** `Cargo.toml` y `Cargo.lock` raíz permanecen con
  **`0` dependencias externas**; `crates/negu-vm` no se toca hasta la etapa `O`
  (`jit-hooks` opt-in).
- **Aislamiento de `unsafe`:** `unsafe_code = "deny"` a nivel del workspace
  `backends/negu-jit/`. El único módulo con `#![allow(unsafe_code)]` es
  `crates/negu-jit/src/wx_mem.rs`, que aplica `W^X` estricto (`mmap`
  `PROT_READ|PROT_WRITE` → copia validada → `mprotect` `PROT_READ|PROT_EXEC` →
  `munmap` en `Drop`, nunca `RWX`).
- **MIR incremental por función (`negu-jit-mir`):** `lower_function` decodifica
  únicamente el rango `[code_offset, code_offset + code_len)` de la función
  solicitada, construye bloques básicos, `pc_to_block`, `live_regs_mask` (`u64`),
  `budget_cost` y `is_safepoint`, y valida invariantes antes de emitir.
- **Subconjunto piloto (`M1`):**
  - Constantes: `LD_UNDEF`, `LD_NULL`, `LD_TRUE`, `LD_FALSE`, `LD_UNINIT`,
    `LDI8`, `LDK` (solo inlineables `Undefined`/`Null`/`Bool`/`Int32`/`Float64`
    canonicalizando `NaN`).
  - Locales: `LDA`, `STA`, `MOV`, `CHECK_TDZ`. (`LD_UNINIT` y `CHECK_TDZ` se
    incluyeron porque `negu-compiler` los emite para variables `let` locales.)
  - Aritmética, bits y unarios: `ADD`, `SUB`, `MUL`, `DIV`, `REM`, `ADD_I8`,
    `SUB_I8`, `MUL_I8`, `REM_I8`, `INC`, `DEC`, `NEG`, `POS`, `BIT_AND`,
    `BIT_OR`, `BIT_XOR`, `SHL`, `SHR`, `USHR`, `BIT_NOT`, `LOG_NOT`.
  - Comparaciones: `LT`, `LE`, `GT`, `GE`, `EQ`, `NE`, `STRICT_EQ`, `STRICT_NE`.
  - Control de flujo y retorno: `JMP`, `JMP_FALSE`, `JMP_TRUE`, `JMP_NULLISH`,
    `LT_JMP_FALSE`, `LE_JMP_FALSE`, `GT_JMP_FALSE`, `GE_JMP_FALSE`, `RET`.
- **Formato de estado y metadatos:** `#[repr(C)] JitExecState` (`48 B`:
  `regs`, `regs_len`, `_pad0`, `acc`, `budget`, `interrupt_ptr`, `exit_reason`,
  `exit_pc`), `PcMapEntry { bc_pc, native_offset }` y
  `SafepointDesc { bc_pc, native_offset, live_regs_mask, budget_charged }`.
- **Política de errores y fallback:** cualquier función no elegible
  (`Generator`, `Async`, `DerivedCtor`, `UsesArguments`, `HasUpvalues`,
  `HasExceptionHandlers`, `BytecodeTooLarge`, `FrameTooLarge`,
  `UnsupportedConstant`, `UnsupportedOpcode`, `InvalidBytecode`), cualquier
  guardia fallida (no-`i32`, overflow, `-0.0`, división no exacta, `USHR >=
  2^31`, TDZ, presupuesto menor que el bloque), interrupción cooperativa en
  back-edge o exceso de límites devuelve control exacto al intérprete sin
  re-ejecutar efectos ni mutar `regs[r]` antes de validar (`INC`/`DEC`).
- **Límites por instancia (`ADR-0080`):** `enabled = false` por defecto,
  `max_code_bytes = 2 MiB`, `max_compiled_functions = 256`,
  `max_fn_bytecode_bytes = 4 096 B`, `max_fn_regs = 64`,
  `max_metadata_bytes = 4 MiB`.

## Evidencia

Entorno de medición: commit base `9f8ffad`, `rustc 1.97.1 (8bab26f4f 2026-07-14)`,
`Linux 7.0.0-56-generic x86_64`, bajo `scripts/limit-load.sh` (75 % de un
núcleo, `nice 15`, `MemoryHigh=2G`, `MemoryMax=3G`, swap `0`, 1 trabajador).
Datos crudos archivados fuera de Git en
`benchmarks/results/m-jit-backend/m2_compare.json` y `m2_sizes.txt`.

Metodología: `100` compilaciones medidas por función (mediana/p95) y `200`
ejecuciones tras `20` iteraciones de calentamiento con verificación de resultado
idéntico a `vm-t1`. Nota: `collatz(837799)` alcanza `2 974 984 576 > i32::MAX`
y dispara correctamente la guardia de overflow; se empleó `collatz(77031)`
(`350` pasos, máximo `21 933 016`).

### Latencia de compilación (mediana / p95 en µs) y bytes de código emitido

| Función | Bytecode | `baseline-x64` (µs / B) | `cranelift-none` (µs / B) | `cranelift-speed` (µs / B) | Ventaja compilación `baseline-x64` |
| --- | ---: | ---: | ---: | ---: | ---: |
| `add1` | `7 B` | `6.07` / `7.59` (`302 B`) | `134.71` / `219.69` (`232 B`) | `210.09` / `235.03` (`224 B`) | **22.2× / 34.6×** |
| `sumLoop` | `44 B` | `7.54` / `11.68` (`675 B`) | `304.64` / `354.40` (`816 B`) | `509.24` / `656.65` (`856 B`) | **40.4× / 67.6×** |
| `gcd` | `36 B` | `8.14` / `14.63` (`739 B`) | `357.56` / `378.89` (`888 B`) | `530.43` / `609.74` (`824 B`) | **44.0× / 65.2×** |
| `collatz` | `66 B` | `9.30` / `17.03` (`1 431 B`) | `809.74` / `984.25` (`2 144 B`) | `1 189.83` / `1 447.33` (`2 040 B`) | **87.1× / 128.0×** |
| `arithMix` | `113 B` | `10.88` / `14.99` (`1 834 B`) | `1 005.99` / `1 456.24` (`2 632 B`) | `1 439.14` / `1 755.87` (`2 496 B`) | **92.5× / 132.3×** |

Todas las funciones ocuparon `1` página mapeada (`4 096 B`) y los mismos bytes
de metadatos (`112 B`–`904 B`).

### Ejecución en régimen estable (mediana / p95 en ns)

| Función | `baseline-x64` | `cranelift-none` | `cranelift-speed` | `vm-t1` (`Engine::invoke`) |
| --- | ---: | ---: | ---: | ---: |
| `add1(41)` | `30` / `30` | `30` / `31` | `40` / `41` | `150` / `151` |
| `sumLoop(1000)` | `2 044` / `2 054` | `2 745` / `2 755` | `2 785` / `2 796` | `30 427` / `61 857` |
| `gcd(1071, 462)` | `50` / `70` | `40` / `51` | `60` / `71` | `231` / `251` |
| `collatz(77031)` | `2 044` / `2 404` | `3 687` / `5 991` | `3 176` / `3 196` | `17 483` / `20 409` |
| `arithMix(12345, 6789)` | `41` / `50` | `60` / `61` | `40` / `41` | `280` / `291` |

Aclaración metodológica: en funciones dominadas por bucle (`sumLoop(1000)` y
`collatz(77031)`), `baseline-x64` supera también a `cranelift-inproc`
(`1.34×`–`1.80×`) porque fija `acc`, `budget`, `regs`, `state` y `TAG_INT32` en
registros *callee-saved* sin *spills* y mueve los stubs de guardia fuera del
cuerpo caliente. Las cifras de `vm-t1` incluyen el coste de despacho de
`Engine::invoke` alrededor de la llamada; la comparación integrada extremo a
extremo corresponde a la etapa `P`.

### Huella binaria (`m2_compare`) y dependencias

| Artefacto | `baseline-x64` (defecto) | con `cranelift-bench` | Diferencia |
| --- | ---: | ---: | ---: |
| `release` (sin `strip`) | `3 108 824 B` | `9 129 176 B` | `+6 020 352 B` |
| `release` (`strip`) | `2 689 232 B` | `7 393 984 B` | `+4 704 752 B` (`2.75×`) |
| `release-size` (fat-LTO, `strip`) | `1 680 344 B` | `3 606 880 B` | `+1 926 536 B` (`2.15×`) |
| Paquetes externos en `Cargo.lock` raíz | `0` (`11` totales) | `0` (`11` totales) | `0` |
| Paquetes externos en `backends/negu-jit/Cargo.lock` | `0` compilados por defecto | `38` (`47` totales) | `+38` |

### Elegibilidad del subconjunto piloto `M1` sobre cargas reales

| Carga | Elegibles | % | Motivos principales |
| --- | ---: | ---: | --- |
| `arithmetic-loop.js` | `0 / 1` | `0.00 %` | `unsupported_opcode:0x4b` (`DECL_GLOBAL`: script top-level) |
| `fibonacci.js` | `0 / 2` | `0.00 %` | `unsupported_opcode:0x0e` (`LOAD_GLOBAL`), `0x4b` |
| `closures.js` | `0 / 3` | `0.00 %` | `has_upvalues` (`1`), `0x4b` (`1`), `0x50` (`MAKE_CELL`: `1`) |
| `app-bundle.js` | `80 / 641` | `12.48 %` | `has_upvalues` (`400`), `0x32` (`GET_PROP`: `80`), `0x50` (`80`), `0x4b` (`1`) |

El resultado confirma que las cargas con llamadas repetidas de funciones puras
locales requieren una carga dedicada (`arithmetic-calls.js` en la etapa `P`) y
explica por qué `arithmetic-loop.js` permanece como control de ejecución única.

## Consecuencias

- **Más fácil:** baja latencia de compilación (6–11 µs), amortización rápida,
  cero dependencias externas en el backend T2 por defecto y mapeo exacto 1:1 de
  `bc_pc`, presupuesto y registros vivos para las etapas `N` y `O`.
- **Más difícil:** soporte nativo AArch64 (`Q`) requerirá un emisor baseline
  AArch64 separado bajo la misma `JitMirFunction` y el mismo `JitExecState`.
- **Impacto en perfiles/ABI:** ninguno en Nano, Core, Full ni en `libnegu`
  (`has_jit = false`, `Cargo.lock` raíz intacto). Habilita la etapa `N`
  (hardening de emisión, `W^X` verificado bajo presión y presupuestos completos
  en Linux x86-64).
