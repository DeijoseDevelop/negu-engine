# ADR-0030: SDK oficial de Go, observabilidad GC/VM, fuzzing continuo y Miri en CI

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5 (cierre de deudas de ecosistema, observabilidad y verificación)
- **Especificación v4.0:** secciones 18, 20, 21, 22 y 23

## Contexto

Tras cerrar las mejoras de rendimiento (`ADR-0027`), completitud del lenguaje
(`ADR-0028`) y conformidad base de Test262 (`ADR-0029`), quedaban cuatro deudas
operativas dentro de las Fases 1 a 5:

1. Completar la cobertura multi-lenguaje de SDKs con el enlace oficial de Go
   (`cgo`), manteniendo el alcance pedido sin añadir otros lenguajes por ahora.
2. Exponer observabilidad estructurada de ciclos de GC (tanto automáticos como
   explícitos) y muestreo ligero de ejecución en la VM sin penalizar el bucle
   caliente cuando no hay observador conectado.
3. Incorporar objetivos de fuzzing continuo (`cargo-fuzz`) sin romper el
   invariante de cero dependencias externas del `Cargo.lock` raíz (`AGENTS.md`
   §3.7), junto con un humo determinista ejecutable en CI.
4. Añadir trabajos de CI para el SDK de Go y para verificación con Miri sobre
   los crates de núcleo (`negu-runtime`, `negu-bytecode`, `negu-gc`).

## Opciones consideradas

### Opción A: SDK Go sobre `negu.h` v1.1.0, `Observer` opcional con hook de GC, `fuzz/` aislado y jobs de CI (adoptada)

- `sdk/go/` envuelve la ABI C estable `libnegu` v1.1.0 mediante `cgo` y un
  trampolín C mínimo (`bridge.c`), respetando afinidad de hilo
  (`runtime.LockOSThread()`), liberación determinista de callbacks con
  finalizadores C y manejo de errores `*StatusError`.
- `negu-gc` añade `GcCycleStats`, `HeapDiagnostics` y un hook opcional
  `Heap::set_gc_hook` invocado en cada ciclo de `Heap::collect` (automático o
  explícito). `negu-vm` añade el trait `Observer` respaldado por
  `Rc<RefCell<Box<dyn Observer>>>` (`#![no_std]`) y muestreo condicionado a la
  comprobación existente `(self.budget & 0xFF) == 0`. `negu-cli` expone
  `--trace-gc` y `--profile-json <salida.json>` en `negu run`.
- `fuzz/` declara un `[workspace]` vacío independiente con `libfuzzer-sys` y
  tres objetivos (`fuzz_parser`, `fuzz_bytecode_verify`, `fuzz_eval_gc`),
  dejando el `Cargo.lock` raíz con cero dependencias externas; en el workspace
  se añade `crates/negu-engine/tests/fuzz_smoke.rs` (PRNG xorshift64
  determinista).
- `.github/workflows/ci.yml` añade `verify-go-sdk` (Go 1.22) y `verify-miri`
  (con constantes reducidas bajo `#[cfg(miri)]` en `gc_stress.rs` para evitar
  timeouts).

### Opción B: incluir `libfuzzer-sys` dentro del workspace raíz

- Descartada porque violaría `AGENTS.md` §3.7 al introducir dependencias
  externas en el `Cargo.lock` del proyecto.

### Opción C: notificar `Observer::on_gc_cycle` únicamente desde `VmContext::collect_garbage`

- Descartada porque omitía los ciclos de GC disparados automáticamente al
  superar `initial_gc_threshold` durante las asignaciones dentro de
  `Heap::collect`.

## Decisión

Se adopta la **Opción A**:

- Se agrega únicamente el SDK oficial de Go (`sdk/go/`); no se agregan SDKs
  adicionales en esta etapa.
- Se añaden `ShapeTable::{len, is_empty}`, `GcCycleStats`, `HeapDiagnostics`,
  `Heap::set_gc_hook`, `Observer`, `VmContext::set_observer`,
  `Engine::heap_diagnostics`, y los flags `--trace-gc` y `--profile-json` en
  `negu run`.
- Se crea el paquete aislado `fuzz/` más la prueba determinista
  `crates/negu-engine/tests/fuzz_smoke.rs` y los trabajos `verify-go-sdk` y
  `verify-miri` en CI.
- Se mantiene intacta la ABI C (`1.1.0`), cero dependencias externas en el
  `Cargo.lock` raíz y `unsafe` aislado exclusivamente en
  `crates/negu-ffi/src/abi.rs`.

## Evidencia

Verificación ejecutada en Linux `x86_64` (`rustc 1.97.1`, Go `1.26.1`):

- Los cinco comandos de `AGENTS.md` §6 (`fmt`, `clippy -D warnings`,
  `cargo test --workspace`, `wasm32-unknown-unknown --no-default-features` y
  `cargo build --workspace`) y `cargo test -p negu-engine --no-default-features`
  pasaron sin errores ni advertencias.
- `crates/negu-engine/tests/phase5_observability.rs` confirmó que los ciclos
  automáticos de GC y la recolección explícita notifican exactamente una vez
  cada uno (`gc_cycles.len() == diag.total_collections`), con
  `shapes_count >= 1` y `samples > 0`.
- `crates/negu-engine/tests/fuzz_smoke.rs` completó 200 programas sintéticos
  aleatorios y 300 mutaciones `.nbc` en `0.33 s` sin pánicos.
- `go test -v ./...` en `sdk/go/` pasó (`TestEvalBytecodeCallbacksPromisesAndGC`,
  `0.004 s`), cubriendo ABI `1.1.0`, `.nbc`, callbacks Go, `Promise`/`PollJobs`,
  GC, `InterruptHandle`, strings/globales, propagación `*StatusError`, `TierT0`
  y ausencia de fugas en `cbTable` tras `Close()`.
- Smoke test CLI `negu run benchmarks/workloads/object-shapes.js --trace-gc
  --profile-json /tmp/negu_prof.json`: salida `997796927:200000`, 5 líneas
  `[gc]` en `stderr` por ciclos automáticos (`shapes_count=337`,
  `total_collections=5`, `peak_bytes=17652161`) y JSON válido con `gc_cycles`
  (5 entradas) y `samples` (1 entrada).
- `grep -c 'source =' Cargo.lock` confirmó `0` dependencias externas en el
  workspace raíz.

## Consecuencias

- Los usuarios de Go disponen de un SDK oficial sobre la misma ABI C estable
  que C11, C++17 y Python 3.
- El diagnóstico de presión de memoria, retención de `Shape`s, pasadas de
  *ephemerons* y puntos calientes de bytecode queda accesible desde Rust y CLI.
- `fuzz/` permite fuzzing continuo real con `cargo-fuzz` sin contaminar el
  `Cargo.lock` principal, y el humo determinista protege cada ejecución de CI.
- La notificación de GC pasa por `Option<GcHook>` únicamente al ejecutar
  `Heap::collect`, y el muestreo de VM solo consulta un booleano local
  `has_observer` cada 256 instrucciones.
