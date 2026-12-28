# ADR-0072: Cierre de la ruta fija de Nano, verificación sin asignaciones y auditoría C4

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (cierre de Entrega 2: etapas C4 y D4)
- **Especificación v4.0:** §§09, 14, 19, 20, 21

## Contexto

`ADR-0069` introdujo `FixedNano<'buf, 'img>` sobre un único búfer `&'buf mut [u8]` sin `unsafe` ni `alloc`, validando inicialmente contra `&VerifiedModule`. `ADR-0071` añadió `verify_borrowed` (`0 alloc`) en `negu-bytecode` y `InstalledProgram` generacional en Core/Nano dinámico. Faltaba:

1. **D4:** conectar `verify_borrowed` directamente a la Región 3 scratch de `FixedNano` para aceptar bytes crudos `.nbc` sin verificar (`install_nbc` y `run_nbc`) con rechazo previo a efectos, instalación atómica y liberación de temporales.
2. **C4:** demostrar con un arnés externo de un solo hilo (`#[global_allocator]` contador y zonas de guarda `0xA5`) que el ciclo completo `crear → verificar bytes crudos → instalar → ejecutar → GC → excepción → OOM → desinstalar → destruir` realiza `0` asignaciones, `0` reasignaciones y `0` liberaciones en el asignador global, y publicar el barrido de capacidades `[32, 64, 128, 256, 512] KiB`.
3. **Capacidades honestas:** promover `FixedHeapStatus::FullFixedBuffer` únicamente donde aplica (`FixedNano` y `compiled_capabilities()` bajo `fixed-handles`), distinguiendo en runtime `Nano::new` (`DynamicOnly`), `Nano::with_fixed_handles`/`with_fixed_budget` (`FixedHandleTablesOnly`) y `FixedNano` (`FullFixedBuffer`).

## Opciones consideradas

### Opción A: Almacenar `BorrowedModule<'img>` completo en `FixedNano::sources`

- `BorrowedModule` incluye `[SectionSummary; 16]` (~512 B por módulo), multiplicando el tamaño en pila/estructura de `FixedNano` por 32 slots (~16 KiB extra). Descartado.

### Opción B: Vista ejecutiva compacta `BorrowedExec<'img>` (`104 B`, `Copy`) y `run_nbc` con copia local covariante

- `BorrowedModule::raw_exec_slices()` expone las 5 sub-slices inmutables (`funcs`, `upvals`, `consts`, `code`, `exc`).
- `BorrowedExec<'img>` ocupa solo `104 B` (`Copy`), se aloja en `InstalledSource::Borrowed` y permite que `install_nbc` verifique sobre la Región 3 del propio búfer con `0 alloc` y `0 unsafe`.
- `run_nbc` copia el arreglo `self.sources` a una variable local covariante para aceptar cualquier `&[u8]` de vida corta, ejecuta y desinstala siempre antes de retornar.

## Decisión

Se adopta la **Opción B**:

1. **D4 (`crates/negu-bytecode/src/verify.rs`, `crates/negu-vm/src/fixed/{vm.rs, mod.rs}`):**
   - `BorrowedModule::raw_exec_slices()`, `BorrowedExec<'img>`, `InstalledSource::Borrowed(BorrowedExec<'img>)` e `install_borrowed_into` (rechazo previo de `RequiresModernRuntime`, `AtomCheckpoint` + rollback atómico ante OOM, internado directo desde `BorrowedAtom::Latin1`/`Utf16Le`).
   - `FixedNano::install_nbc(&mut self, raw: &'img [u8])`, `FixedNano::run_nbc(&mut self, raw: &[u8], host: Option<&mut dyn FixedHostHandler>)`, y accessors ligeros `instruction_budget`, `max_modules`, `has_random` y `total_buffer_bytes`.
   - `VerifyError::ScratchExhausted` se mapea explícitamente a `FixedError::ScratchExhausted`.
2. **Capacidades (`crates/negu-gc/src/heap.rs`, `crates/negu-vm/src/context.rs`, `crates/negu-engine/src/lib.rs`):**
   - `Heap::has_fixed_limits()` y `VmContext::has_fixed_limits()` pasan a ser públicos.
   - `compiled_capabilities()` reporta `FixedHeapStatus::FullFixedBuffer` con `feature = "fixed-handles"`.
   - `Engine::context_capabilities` y `Nano::capabilities` distinguen `FixedHandleTablesOnly` (cuando `has_fixed_limits()`) de `DynamicOnly`.
   - Se añade `fixed_nano_capabilities(&FixedNano)` reportando `FixedHeapStatus::FullFixedBuffer`.
3. **C4 (`crates/negu-engine/tests/fixed_nano_zero_alloc.rs`, `crates/negu-engine/examples/fixed_nano_sweep.rs`):**
   - Arnés `CountingAlloc` (`#![allow(unsafe_code)]` exclusivamente en el binario de prueba, `0 unsafe` en los crates del núcleo) con zonas de guarda de `64 B` (`0xA5`) antes y después del búfer.
   - Barrido reproducible en `[32, 64, 128, 256, 512] KiB` archivado en `benchmarks/results/c4-fixed-nano/sweep.json`.

## Evidencia

### Pruebas `fixed_nano_zero_alloc` (`--release -- --test-threads=1`, `25.33 s`)

- `fixed_nano_full_lifecycle_uses_zero_global_allocs`: **`(0, 0, 0)`** (`alloc`, `realloc`, `dealloc`), guardas `0xA5` intactas.
- `fixed_nano_adversarial_inputs_fault_injection_and_isolation_zero_alloc`: **`(0, 0, 0)`**, guardas intactas; cubre truncamiento, CRC inválido, 5 imágenes modernas (`BigInt`, `RegExp`, `async`, `generator`, módulo ES), `ScratchExhausted`, inyección de fallo por reserva (`0..8`) con rollback atómico, cancelación vía `AtomicBool` prestado y rechazo cruzado entre 2 instancias aisladas.
- `fixed_nano_10000_invocations_steady_state_zero_alloc`: **`(0, 0, 0)`**, guardas intactas; tras 10 000 invocaciones y GC, `installed_programs = 1`, `permanent_roots`, `live_objects`, `live_strings` y `payload_used_bytes` permanecen idénticos.
- `fixed_nano_install_nbc_parity_across_buffer_sizes`: **`(0, 0, 0)`**, guardas intactas y paridad byte a byte contra `Nano` dinámico en las 11 cargas.

### Barrido `fixed_nano_sweep` (`release`, Linux x86-64, `benchmarks/results/c4-fixed-nano/sweep.json`)

| Carga | `.nbc` (B) | 32 KiB | 64 KiB | 128 KiB | 256 KiB | 512 KiB |
|---|---:|---:|---:|---:|---:|---:|
| `startup` | 246 | OK `2016 B / 0 gc` | OK `2016 B / 0 gc` | OK `2016 B / 0 gc` | OK `2016 B / 0 gc` | OK `2016 B / 0 gc` |
| `arithmetic-loop` | 319 | OK `2048 B / 0 gc` | OK `2048 B / 0 gc` | OK `2048 B / 0 gc` | OK `2048 B / 0 gc` | OK `2048 B / 0 gc` |
| `rules-short` | 933 | OK `6784 B / 7 gc` | OK `13480 B / 2 gc` | OK `28408 B / 1 gc` | OK `33664 B / 0 gc` | OK `33664 B / 0 gc` |
| `host-calls` | 350 | OK `4240 B / 2 gc` | OK `6904 B / 0 gc` | OK `6904 B / 0 gc` | OK `6904 B / 0 gc` | OK `6904 B / 0 gc` |
| `fibonacci` | 341 | `StackOverflow` | OK `2016 B / 0 gc` | OK `2016 B / 0 gc` | OK `2016 B / 0 gc` | OK `2016 B / 0 gc` |
| `service-steady` | 1 012 | OK `7280 B / 10 gc` | OK `14152 B / 4 gc` | OK `29584 B / 1 gc` | OK `48216 B / 0 gc` | OK `48216 B / 0 gc` |
| `plugin-sandbox` | 872 | OK `5080 B / 1 gc` | OK `5288 B / 0 gc` | OK `5288 B / 0 gc` | OK `5288 B / 0 gc` | OK `5288 B / 0 gc` |
| `json-roundtrip` | 729 | OK `7760 B / 97 gc` | OK `13656 B / 36 gc` | OK `27440 B / 15 gc` | OK `51888 B / 7 gc` | OK `51888 B / 7 gc` |
| `richards` | 6 454 | `OutOfMemory` | OK `17064 B / 342 gc` | OK `23976 B / 142 gc` | OK `40552 B / 69 gc` | OK `40552 B / 69 gc` |
| `deltablue` | 12 046 | `OutOfMemory` | `OutOfMemory` | `OutOfMemory` | OK `108544 B / 4199 gc` | OK `167032 B / 1699 gc` |
| `closures` | 658 | `OutOfMemory` | `OutOfMemory` | `OutOfMemory` | `OutOfMemory` | OK `66776 B / 493 gc` |

Las mediciones y pruebas de este ADR se ejecutaron en escritorio Linux x86-64 bajo `scripts/limit-load.sh`; **no certifican por sí solas una placa embebida concreta** (tamaño de pila nativa, alineación de hardware y latencia de reloj deben validarse en el target real).

## Consecuencias

- **Más fácil:** los hosts embebidos pueden pasar un búfer fijo y bytes `.nbc` sin verificar y ejecutar Nano T0 con cero asignaciones globales, cero `unsafe` en el núcleo y capacidades observables precisas (`FullFixedBuffer`).
- **Más difícil / límites:** `FixedNano` sigue siendo T0 sin capa moderna (`RegExp`/`BigInt`/`Promise`/módulos ES); la imagen `.nbc` debe permanecer viva mientras el `FixedProgram` esté instalado (o usarse `run_nbc` para ejecuciones efímeras).
- **Cierre de Entrega 2:** quedan completadas y verificadas las etapas `C1`–`C4` y `D1`–`D6`.
