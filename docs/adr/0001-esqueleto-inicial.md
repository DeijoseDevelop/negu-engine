# ADR-0001: Esqueleto inicial del workspace y edición de Rust

- **Estado:** aceptado
- **Fecha:** 2026-12-24
- **Fase del roadmap:** 0–1 (preparación)
- **Especificación v4.0:** secciones 07, 16, 18

## Contexto

Arranque del repositorio. La especificación define la organización modular
(sección 18: crates + backends + plataformas) y exige separación compilador/
runtime, núcleo `no_std` y perfiles configurables, pero no fija la edición
de Rust ni la forma exacta del andamiaje inicial.

## Opciones consideradas

### Opción A: Rust edition 2024 con resolver 3 (adoptada)

- Proyecto nuevo sin código legado: no hay coste de migración.
- Restricciones adicionales de `unsafe` y FFI en la edición 2024 son
  directamente relevantes para GC, VM y FFI.
- `resolver = "3"` añade resolución consciente de `rust-version`.
- Riesgo: requiere rustc ≥ 1.85; aceptable porque controlamos el toolchain.

### Opción B: Rust edition 2021

- Máxima compatibilidad con toolchains antiguos y bibliografía existente.
- Descartada: implicaría migración futura sin beneficio presente; el
  ecosistema estable actual ya soporta 2024.

### Opción C: posponer la estructura de crates

- Empezar con un solo crate y dividir después.
- Descartada: la separación de dependencias es un invariante arquitectónico
  (sección 07); es más barato nacer con ella que refactorizarla con código
  acoplado.

## Decisión

1. Workspace Cargo con los nueve crates de la sección 18
   (`negu-engine`, `negu-runtime`, `negu-compiler`, `negu-bytecode`,
   `negu-vm`, `negu-gc`, `negu-builtins`, `negu-ffi`, `negu-cli`) y los
   directorios `backends/`, `platforms/`, `benchmarks/`, `fuzz/`,
   `conformance/`, `docs/`.
2. `edition = "2024"`, `resolver = "3"`, `publish = false`,
   `unsafe_code = "deny"` a nivel workspace.
3. Pipeline end-to-end provisional: suma de enteros como única sintaxis,
   `Program` en memoria (no es `.nbc`), VM provisional e intérprete T0 como
   camino único. Este andamiaje existe para ejercitar la arquitectura en
   capas y será reemplazado por los prototipos de la Fase 1.
4. `negu-compiler` como feature opcional de `negu-engine` desde el primer
   commit, para garantizar que la separación compilador/runtime nunca se
   rompe inadvertidamente.
5. Cero dependencias externas.

**No se decide aquí** (queda para sus propios ADRs): la ISA virtual, el
formato `.nbc`, las referencias de heap, la codificación de strings ni la
ABI C. `Program` no fija ninguna de esas decisiones.

## Evidencia

Decisión estructural sin componente de rendimiento medible todavía. La
validación del andamiaje es funcional: los 9 crates compilan, 3 pruebas
pasan, clippy/fmt limpios, y el núcleo verifica para
`wasm32-unknown-unknown` sin `std` ni compilador
(`cargo check -p negu-engine --no-default-features`).

## Consecuencias

- Más fácil: cumplir los invariantes de capas desde el primer día; medir
  tamaño binario por crate en CI; ejecutar el pipeline end-to-end en cada
  experimento de la Fase 1.
- Más difícil: cambios transversales pequeños requieren tocar varios crates;
  el andamiaje del compilador debe reemplazarse por completo en la Fase 3 y
  no debe crecer como si fuera el frontend real.
- Pendiente: fijar `rust-version` (MSRV) y `rust-toolchain.toml` cuando el
  laboratorio de la Fase 0 requiera reproducibilidad exacta del compilador.
