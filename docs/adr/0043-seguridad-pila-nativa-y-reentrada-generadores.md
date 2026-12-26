# ADR-0043: Proteger la pila nativa y rechazar reentrada en generadores activos

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 6 (consolidación previa a Fase 7)
- **Especificación v4.0:** secciones 02, 11, 18 y 20

## Contexto

Una auditoría externa y nuestra reproducción interna confirmaron dos fallos
graves para embebedores que permitían abortar el proceso anfitrión con
`SIGABRT` (`fatal runtime error: stack overflow, aborting`, código `134`),
inmune a `catch_unwind` en `libnegu`:

1. **Reentrada en un generador activo (`GeneratorState::Executing`):**
   `function* g(){ it.next(); yield } var it = g(); it.next()` volvía a entrar
   en `resume_generator_raw` sin comprobar el estado `Executing`, incumpliendo
   ECMA-262 §27.5.3.3 y agotando la pila nativa de Rust.
2. **Recursión nativa no acotada respecto al tamaño real de pila:**
   `function* g() { yield* g(); } g().next()`, `async function*`, cadenas de
   `Proxy`, callbacks de `Array.map` y `eval` recursivo reentran en
   `run_until_depth` consumiendo `~65–85 KiB` por nivel en `debug` y `~2–4 KiB`
   en `release`. El límite lógico `max_call_depth = 1024` permitía desbordar
   hilos de `1–2 MiB` (pila típica de Windows y `std::thread::spawn`) y pilas
   de `8 MiB` en `debug`.

## Opciones consideradas

### Opción A: depender únicamente de `max_call_depth = 1024`

- Descartada: no protege contra desbordamientos de pila nativa en `debug`
  (`limit=96` aborta en `8 MiB`) ni en `release` sobre hilos de `1–2 MiB`.

### Opción B: estado `Executing` + eliminar `GeneratorData::clone` + `max_native_depth` independiente

- Rechazar `GeneratorState::Executing` devolviendo `TypeError("Generator is already running")`
  capturable por `try/catch` en JS.
- Tomar `regs`, `saved_iters` y `args` con `core::mem::take` en lugar de
  clonar `GeneratorData` completo en pila dentro de `resume_generator_raw`.
- Incorporar `max_native_depth` / `active_native_depth` en `VmContext`
  (por defecto `8` en `debug` y `128` en `release`), restaurado con
  `HostCallGuard` y `Runner::with_native_depth` en `resume_generator_raw`,
  `invoke_callback`, `run_host_callback`, `proxy_*` y `eval`.
- Exponer `VmContext::with_max_native_depth` para hosts con pilas más pequeñas
  o más grandes.

## Decisión

Se adopta la **Opción B**. Cualquier reentrada en un generador en ejecución
lanza `TypeError`, y cualquier recursión nativa excesiva en generadores,
`Proxy`, callbacks nativos, callbacks del host o `eval` devuelve
`VmError::StackOverflow` sin abortar el proceso.

## Evidencia

Suite nueva `crates/negu-engine/tests/embedder_safety.rs` ejecutada en un
`std::thread` con **pila de `1 MiB` (`1024 * 1024 B`)**, verificando tanto en
`debug` como en `release`:

- `function* g() { it.next(); yield 1; } var it = g(); it.next()` →
  `TypeError:Generator is already running` capturable en JS y
  `NeguStatus::Exception` a través de la ABI C (`crates/negu-ffi/tests/ffi_integration.rs`).
- `yield* g()`, `yield g().next().value`, `async function*`, `return g().next().value`,
  `Proxy` recursivo, `Array.map` recursivo y `eval` recursivo →
  `Error::StackOverflow` sin `SIGABRT`.

Antes de este cambio, los 4 casos de generadores y el `Proxy`/`Array.map`
recursivos abortaban con `exit=134` en `debug` (`8 MiB`), y `yield* g()`
abortaba también en `release` con pilas de `1 MiB` y `2 MiB`.

## Consecuencias

- Se elimina el riesgo de `SIGABRT` desde scripts cortos en hilos de `1–2 MiB`.
- `max_native_depth` es independiente de `max_call_depth`: las llamadas JS
  planas (`f() -> f()`) siguen permitiendo `1024` marcos en heap.
- En el perfil `debug`, la profundidad máxima de callbacks/generadores
  anidados se acota a `8` para garantizar seguridad incluso bajo `1 MiB`.
- Queda como mejora opcional de rendimiento (Fase 7+) ejecutar la reanudación
  de generadores de forma plana en `self.frames` si alguna carga real necesita
  profundidades de generadores anidados mayores a `128`.
