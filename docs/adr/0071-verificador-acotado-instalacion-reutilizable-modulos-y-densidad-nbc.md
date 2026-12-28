# ADR-0071: Verificador acotado sin asignaciones, instalación reutilizable, módulos ES y densidad `.nbc`

- **Estado:** aceptado
- **Fecha:** 2026-12-28
- **Fase del roadmap:** 5+ (preparación previa a Fase 7, etapas D1, D2, D3, D5 y D6)
- **Especificación v4.0:** §§08, 09, 19, 20, 21

## Contexto

La auditoría del contenedor `.nbc` y de su ciclo de vida (`D1`, baseline archivado en `benchmarks/results/d1-nbc-format/before.json`) expuso cuatro carencias concretas antes de cerrar la ruta fija de `FixedNano` (`D4`/`C4`):

1. **Verificación dependiente de `alloc` (`D2`):** `decode_and_verify` materializa `Vec` de secciones, átomos, constantes, funciones, upvalues, excepciones, importaciones/exportaciones, depuración y destinos de salto, impidiendo verificar bytes crudos `.nbc` directamente dentro del búfer fijo de `FixedNano`.
2. **Fuga de raíces permanentes y ausencia de reinstalación segura (`D3`):** `VmContext::install_module` empujaba cada constante `String`/`BigInt` a `self.roots` sin cerrar el `RootScope` al publicar el módulo, y `self.modules` crecía monótonamente sin reutilización ni validación generacional de handles.
3. **Resolución y ciclo de vida de módulos ES incompletos (`D5`):** los especificadores relativos crudos (p. ej. `./util.mjs`) se insertaban en `module_cache`, colisionando entre subdirectorios homónimos; faltaba pre-registro `Evaluating` para ciclos `a <-> b` con *live bindings*, caché de errores repetidos (`Failed`) y distinción explícita `ProgramKind::{Script, Module}` para rechazar módulos vacíos en Nano.
4. **Sobrecoste binario en `.nbc` (`D6`):** `encode` escribía una entrada de directorio `SectionKind::Modules` vacía (`20 B`) en todo script sin `import`/`export`, `emit_number` emitía `Float64` (`9 B`) para enteros exactos en `i32::MIN..=i32::MAX` fuera de `-128..=127`, `UnaryOp::Neg` emitía `arg + op::NEG` sobre literales numéricos y `ConstPool::intern` no canonicalizaba `NaN`.

## Opciones consideradas

### Opción A: Crear un formato binario paralelo `.nbc-nano`

- Duplicaría codificador, verificador, desensamblador y herramientas de diagnóstico, rompiendo el invariante arquitectónico de un único formato `.nbc` entre perfiles (`AGENTS.md` §3.5). Descartado.

### Opción B: Mantener `.nbc` v1.0/v1.1/v1.2 retrocompatible y añadir vista prestada `verify_borrowed`, `InstalledProgram` generacional, enlace ES en dos fases y compactación compatible

- Cero cambios incompatibles de cabecera, secciones o opcodes (`v1.0`/`v1.1`/`v1.2` siguen verificando y ejecutando igual).
- `verify_borrowed` opera en `0 alloc` y `0 unsafe` usando únicamente un bitset scratch reutilizable por función (`max_fn_code_len.div_ceil(8)` bytes, 2 pasadas para saltos).
- `InstalledProgram` añade `(context_id, slot, generation)` manteniendo `pub modules: Vec<LoadedModule>` para no romper `aot`, `deopt` ni `backends/negu-aot-rt`.

## Decisión

Se adopta la **Opción B**:

1. **D2 — Verificador prestado cero-`alloc` (`crates/negu-bytecode/src/{verify.rs, lib.rs}`):**
   - Se añaden `VerifyError::ScratchExhausted`, `BorrowedAtom<'a>`, `BorrowedModule<'a>` (`Clone, Copy, Debug`), `required_verify_scratch(bytes)` y `verify_borrowed(bytes, scratch)`.
   - Comprobación de solapamiento de secciones por inserción sobre `[ (u64, u64); MAX_SECTION_COUNT ]`, validación en el mismo orden que `decode_and_verify` y doble pasada para destinos de salto sobre el bitset `scratch`.
   - Re-exportado desde `negu-engine`.
2. **D3 — `InstalledProgram` reutilizable y raíces ligadas al módulo (`crates/negu-vm/src/{context.rs, frame.rs, tier1.rs, lib.rs, async_mod.rs, stdlib1.rs, stdlib2.rs, aot.rs}`, `crates/negu-engine/src/lib.rs`):**
   - Se añaden `VmError::InvalidProgram` y `Error::InvalidProgram` (mapeado a `NeguStatus::Verify` en `negu-ffi/src/state.rs` sin alterar la ABI C, y formateado en `negu-cli/src/main.rs`).
   - Se añaden `context_id` (`AtomicU64` con respaldo `AtomicU32` para targets sin atómicos de 64 bits), `InstalledProgram`, `module_generations` (impar = activo, par = desinstalado), `free_module_slots`, `active_module_count` y `uninstalled_sentinel` (para liberar `Arc<VerifiedModule>` al desinstalar).
   - `ContextRoots`, `VmRoots` y `CombinedRoots` trazan `string_consts`/`bigint_consts` directamente vía `trace_modules`; `load_module_for`/`install_program_for` cierran siempre el `RootScope` temporal.
   - `Tier1State` incorpora `register_or_reuse_module` e `invalidate_module` (acotando `fn_idx` en `site_key` para aislar `mod_id` en bits `44..62`), impidiendo colisiones de IC al reutilizar slots.
   - Comprobación de `is_module_active` en `entry_runner`, llamadas `FunctionTarget::Bytecode` y `aot::load_const`.
   - Nuevas APIs: `VmContext::{install_program, uninstall_program, installed_program_count}`, `negu_vm::{invoke_program, install_nano_program, invoke_nano_program}`, `Engine::{install_module, invoke, uninstall}` y `Nano::{install, install_module, invoke, uninstall}`.
3. **D5 — Módulos ES explícitos y enlace en dos fases (`crates/negu-vm/src/{context.rs, async_mod.rs}`, `crates/negu-engine/src/lib.rs`):**
   - `ModuleEvalRecord::{Evaluating(u32), Evaluated(u32), Failed(u32, VmError)}` en `module_cache` indexada exclusivamente por `canonical_id`, más `module_spec_maps` por módulo emisor.
   - `ProgramKind::{Script, Module}`, `Engine::{run_program, eval_es_module_nbc}` y `Nano::run_program` (rechaza `ProgramKind::Module` incluso sin imports/exports con `VerifyError::RequiresModernRuntime`).
   - `Engine::eval_module` enlaza recursivamente en fase 1 (pre-registro `Evaluating` antes de bajar a dependencias, post-orden al finalizar, limpieza en fallo de enlace) y evalúa en fase 2 (cacheo de `Failed` y retirada de módulos aún no iniciados).
   - `import_binding` recibe `owner_mod_id` y pre-reserva celdas `Upvalue` compartidas para ciclos `a <-> b`; `export_binding` reutiliza esa celda en el marco activo y deja de empujar exportaciones permanentes a `self.roots`.
4. **D6 — Densidad `.nbc` y compatibilidad (`crates/negu-bytecode/src/format.rs`, `crates/negu-compiler/src/codegen.rs`):**
   - `encode` omite `SectionKind::Modules` cuando no hay importaciones ni exportaciones.
   - `FnBuilder::emit_number` emite `Constant::Int32` (`5 B`) para enteros exactos en `i32::MIN..=i32::MAX` fuera de `-128..=127`, preservando estrictamente `-0.0` como `Constant::Float64`.
   - `UnaryOp::Neg` sobre `ExprKind::Number(n)` pliega directamente a `emit_number(-n)`.
   - `ConstPool::intern` canonicaliza `NaN` (`0x7ff8_0000_0000_0000`) sin fusionar `-0.0` y `+0.0`.

## Evidencia

Mediciones `crates/negu-engine/examples/nbc_report.rs` en `release` (`benchmarks/results/d1-nbc-format/before.json` → `after.json`, modo `compact`, `wide_insns = 0` en las 16 cargas):

| Carga | Antes (B) | Después (B) | Delta (B) | Constantes antes → después (B) | Scratch máx. (B) |
|---|---:|---:|---:|---:|---:|
| `startup` | 266 | 246 | -20 | 4 → 4 | 5 |
| `fibonacci` | 361 | 341 | -20 | 4 → 4 | 7 |
| `arithmetic-loop` | 343 | 319 | -24 | 13 → 9 | 12 |
| `string-build` | 518 | 494 | -24 | 28 → 24 | 25 |
| `array-ops` | 627 | 599 | -28 | 27 → 19 | 34 |
| `object-shapes` | 602 | 574 | -28 | 27 → 19 | 34 |
| `closures` | 686 | 658 | -28 | 22 → 14 | 32 |
| `app-bundle` | 69 004 | 68 728 | -276 | 2 130 → 1 874 | 322 |
| `richards` | 6 506 | 6 454 | -52 | 141 → 109 | 116 |
| `deltablue` | 12 083 | 12 046 | -37 | 150 → 134 | 207 |
| `rules-short` | 957 | 933 | -24 | 48 → 44 | 38 |
| `json-roundtrip` | 749 | 729 | -20 | 33 → 33 | 39 |
| `host-calls` | 370 | 350 | -20 | 14 → 14 | 14 |
| `promises-burst` | 545 | 521 | -24 | 13 → 9 | 11 |
| `plugin-sandbox` | 897 | 872 | -25 | 23 → 19 | 39 |
| `service-steady` | 1 052 | 1 012 | -40 | 104 → 84 | 44 |

En modo `debug`, cada carga obtiene exactamente el mismo ahorro absoluto (`-20` a `-276 B`).

Pruebas verificadas:
- `negu-bytecode --test verifier_fuzz`: `8/8` (equivalencia total `decode_and_verify` vs `verify_borrowed`, `ScratchExhausted` en `need - 1`, truncamientos, mutaciones, saltos inválidos, handlers cruzados, ciclo `parent_fn`, `RequiresModernRuntime` y fixtures binarios congelados v1.0/v1.1/v1.2 rechazando v1.3/v2.0/sección desconocida).
- `negu-engine --features "compiler,nano,fixed-handles" --test installed_program`: `6/6` (10 000 invocaciones en Core y Nano dinámico con raíces/objetos/strings constantes, reutilización de 500 slots con `max_modules=4`, `Arc::strong_count == 1` tras desinstalar, rechazo cruzado/desinstalado/closure escapado, presupuesto/interrupción, `Constant::Int32` incl. `-200000`/`i32::MIN`, preservación de `-0.0` y ejecución de v1.0/v1.1/v1.2).
- `negu-engine --features "compiler,nano,fixed-handles,intl" --test phase5_async_modules_intl`: `11/11` (módulo vacío vs script + rechazo en Nano, imports relativos homónimos, diamante de evaluación única, ciclo `c1 <-> c2` con *live bindings*, caché de error repetido y aislamiento entre contextos).
- `negu-engine --test fuzz_smoke`: `1/1` (comprobando equivalencia de `verify_borrowed` sobre 300 mutaciones).

## Consecuencias

- **Más fácil:** `FixedNano` puede verificar imágenes `.nbc` crudas en su región scratch sin asignar memoria (`D4`/`C4`); hosts embebidos y servidores pueden instalar, invocar y desinstalar programas repetidamente sin fugas; los grafos de módulos ES soportan rutas homónimas, ciclos y cacheo de errores.
- **Más difícil / límites:** `install_module` exige actualizar el índice de generación y limpiar las ICs del slot reutilizado en `Tier1State`; `verify_borrowed` recorre las secciones de longitud variable (`atoms`, `constants`) linealmente por índice, adecuado para instalación pero no para consulta aleatoria repetida en el bucle caliente.
- **Compatibilidad:** `.nbc` v1.0/v1.1/v1.2, `LoadedModule` y la ABI C (`libnegu`) permanecen retrocompatibles sin cambios de firma.
