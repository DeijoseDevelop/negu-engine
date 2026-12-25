# ADR-0026: Compatibilidad de pruebas de `negu-lab` en Windows y macOS (`rss-run`)

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5 (mantenimiento P0)
- **Especificación v4.0:** secciones 21 y 22 (laboratorio reproducible y soporte P0)

## Contexto

Al ejecutar el flujo CI `verify-windows` (`cargo test --workspace` en
`windows-latest` con MSVC), todos los crates del motor, GC, VM, CLI y FFI
pasaron, pero 3 pruebas unitarias de `negu-lab` en
`benchmarks/lab/src/measure.rs` fallaron al compilar
`benchmarks/loaders/rss-run.c`:

- `fatal error: sys/resource.h: No such file or directory`

Las tres pruebas (`measures_echo_process_without_inheriting_parent_rss`,
`detects_truncated_and_invalid_utf8_stdout` y `captures_stderr_on_child_failure`)
ejercitan específicamente el lanzador POSIX `rss-run.c` (`fork`/`wait4`/`rusage`)
y utilidades de shell Unix (`echo`, `sh -c`, `/dev/zero`).

Al auditar macOS por el mismo motivo, se detectó que `rss-run.c` define
`#define _POSIX_C_SOURCE 200809L` sin `#define _DARWIN_C_SOURCE`. En el SDK de
macOS, `<sys/wait.h>` oculta `wait4()` bajo `_POSIX_C_SOURCE` estricto si no
se habilita `_DARWIN_C_SOURCE`, lo que provoca errores de declaración implícita
en Apple Clang moderno.

## Opciones consideradas

### Opción A: acotar pruebas POSIX con `#[cfg(unix)]` y definir `_DARWIN_C_SOURCE` en macOS (adoptada)

- En `benchmarks/lab/src/measure.rs`, marcar con `#[cfg(unix)]` el helper
  `test_shim` y las tres pruebas que dependen de `rss-run.c` y utilidades de
  shell Unix; mantener `stats_handles_empty_constant_and_percentiles` activa en
  todas las plataformas.
- En `benchmarks/loaders/rss-run.c`, definir `#define _DARWIN_C_SOURCE` bajo
  `#ifdef __APPLE__` antes de incluir cabeceras del sistema para exponer
  `wait4()` en macOS.
- Cambio mínimo, sin añadir dependencias ni código de medición Windows sin
  demanda actual.

### Opción B: portar `rss-run.c` a la API Win32 (`CreateProcess` + `GetProcessMemoryInfo`)

- Posible en el futuro si se decide ejecutar el laboratorio comparativo
  `negu-lab` en Windows, pero fuera de alcance para la verificación P0 actual
  (donde los motores de referencia fijados y sus scripts se compilan sobre
  POSIX).

### Opción C: excluir `negu-lab` de `cargo test --workspace` en `ci.yml`

- Descartada: debilitaría la verificación automática y ocultaría las pruebas
  multiplataforma de `manifest.rs`, `report.rs` y `stats()`.

## Decisión

Se adopta la **Opción A**:

1. `test_shim` y los tres tests POSIX de `benchmarks/lab/src/measure.rs` pasan
   a `#[cfg(unix)]`.
2. `benchmarks/loaders/rss-run.c` añade `#ifdef __APPLE__` /
   `#define _DARWIN_C_SOURCE` / `#endif` antes de los `#include`.
3. `negu-lab` sigue siendo parte de `cargo test --workspace` en Linux, Windows
   y macOS.

## Evidencia

Verificación ejecutada en Linux `x86_64` (`rustc 1.97.1`):

- `cargo fmt --all --check` → OK.
- `cargo clippy -p negu-lab --all-targets -- -D warnings` → OK.
- `cargo test -p negu-lab` → `10/10 ok` (incluye compilación y ejecución de
  `rss-run.c` con el nuevo bloque `#ifdef __APPLE__`).
- `cargo check --workspace --all-targets --target x86_64-pc-windows-msvc` → OK
  (cero errores y cero warnings).
- `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown` → OK.
- La validación real en los runners de Windows y macOS se confirma al ejecutar
  `.github/workflows/ci.yml` tras publicar el commit.

## Consecuencias

- `cargo test --workspace` deja de intentar compilar `<sys/resource.h>` en
  Windows mientras sigue probando `manifest`, `report` y `stats`.
- En macOS, `wait4()` queda visible en `<sys/wait.h>` evitando errores de
  declaración implícita en Apple Clang.
- Si en el futuro se ejecuta `negu-lab measure` nativamente en Windows, hará
  falta un ADR específico para el backend de medición de RSS Win32.
