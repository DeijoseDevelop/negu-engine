# ADR-0032: Contrato de runtime AOT, ganchos en `negu-vm` y MIR/CFG común

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 6 (AOT nativo — base arquitectónica)
- **Especificación v4.0:** secciones 07, 08, 12, 18, 20 y 24

## Contexto

La Fase 6 exige implementar el backend opcional de compilación nativa AOT
(`backends/negu-aot/`) y evaluar empíricamente **Cranelift vs. LLVM**
(`AGENTS.md` §4). La especificación v4.0 (§12 y §24) fija dos restricciones no
negociables:

1. `negu-aot` jamás se enlaza ni activa en los perfiles por defecto del motor,
   y el workspace raíz mantiene **cero dependencias externas** (`AGENTS.md`
   §3.7 y §9).
2. El código nativo AOT no duplica semántica ECMAScript: objetos dinámicos,
   coerciones, `Proxy`, accesores, excepciones, `BigInt`, ICs y GC viven en el
   runtime compartido (`negu-vm`, `negu-gc`, `negu-runtime`, `negu-builtins`).

Además, `Array.prototype.sort` y las reacciones de `Promise` pueden invocar
callbacks JavaScript desde código nativo de `negu-vm`; por tanto se necesita
un canal seguro de enraizamiento GC y despacho bidireccional `VM ↔ AOT`.

## Opciones consideradas

### Opción A: workspace aislado `backends/negu-aot/`, ganchos seguros en `negu-vm` y MIR/CFG compartido (adoptada)

- `backends/negu-aot/Cargo.toml` declara su propio `[workspace]` (mismo patrón
  que `fuzz/` en `ADR-0030`), aislando las futuras dependencias de Cranelift
  del `Cargo.lock` raíz.
- `crates/negu-vm/src/aot.rs` (`#![no_std]`, cero `unsafe`) añade
  `AotRootTracer`, `AotDispatcher`, `AotCallOutcome` y helpers públicos que
  reutilizan directamente `Runner`, `Heap`, `ops` y `Tier1State`. Un único
  campo `skip_root_handlers` en `Runner` deja escapar excepciones al marco
  AOT llamador preservando intactos los `try`/`catch`/`finally` de llamadas
  anidadas.
- `negu-aot-mir` (cero dependencias externas) transforma `VerifiedModule`
  (`.nbc` v1.2, incluyendo `WIDE`) a un CFG tipado de `BasicBlock`s con
  clasificador `AotEligibility` (`Native` vs. `Fallback`).
- `negu-aot-rt` (`staticlib` + `rlib`) concentra todo `unsafe` en
  `src/abi.rs` con comentarios `// SAFETY:` y define `AotFrame` enlazado en la
  pila nativa, `AotRtHeader` (`budget` en offset `0`) y la ABI C
  `negu_aot_rt_*` (incluyendo ruta rápida directa nativo→nativo en
  `negu_aot_rt_call`).

### Opción B: duplicar un runtime ECMAScript independiente en `negu-aot-rt`

- Descartada por violar v4.0 §12 y §24 (alto riesgo de divergencia semántica
  frente a T0).

### Opción C: incorporar `cranelift-*` al workspace raíz

- Descartada por romper el invariante de cero dependencias externas en el
  `Cargo.lock` raíz (`AGENTS.md` §3.7).

## Decisión

Se adopta la **Opción A**:

- Se incorporan `crates/negu-vm/src/aot.rs` y los ganchos opcionales
  `aot_root_tracer` / `aot_dispatcher` en `VmContext`, `ContextRoots`,
  `VmRoots`, `CombinedRoots` y `Runner`.
- Se crea el workspace aislado `backends/negu-aot/` con `negu-aot-mir` y
  `negu-aot-rt`, preparando el terreno para los prototipos duales Cranelift y
  LLVM (`ADR-0033`).
- Se mantiene intacta la ABI C (`libnegu` v1.1.0), cero dependencias externas
  en el `Cargo.lock` raíz y `unsafe` confinado exclusivamente a
  `crates/negu-ffi/src/abi.rs` (en `crates/`) y
  `backends/negu-aot/crates/negu-aot-rt/src/abi.rs` (en `backends/negu-aot/`).

## Evidencia

Verificación ejecutada en Linux `x86_64` (`rustc 1.97.1`):

- Los cinco comandos de `AGENTS.md` §6 (`fmt`, `clippy -D warnings`,
  `cargo test --workspace`, `wasm32-unknown-unknown --no-default-features`,
  `cargo build --workspace`) pasaron sin errores ni advertencias.
- `negu-aot-mir` y `negu-aot-rt` pasaron `fmt`, `clippy -D warnings` y
  `cargo test` (`lowers_all_eight_workloads_as_native_eligible`: las 8 cargas
  de `benchmarks/workloads/` clasifican el 100% de sus funciones como
  `AotEligibility::Native`; `marks_generators_async_and_finally_as_fallback`
  verifica la derivación segura al intérprete).
- `backends/negu-aot/Cargo.lock` registra `0` dependencias externas tras este
  bloque.

## Consecuencias

- Los backends Cranelift y LLVM (`ADR-0033`) compartirán exactamente el mismo
  CFG (`negu-aot-mir`), el mismo runtime estático (`negu-aot-rt`) y el mismo
  mecanismo de enraizamiento GC y fallback.
- El perfil mínimo del motor (`negu-engine --no-default-features` en
  `wasm32-unknown-unknown`) no añade dependencias ni `unsafe`.
- Los hooks `aot_root_tracer` / `aot_dispatcher` permanecen en `None` en toda
  ejecución T0/T1 estándar (solo una lectura de `Option` en llamadas).
