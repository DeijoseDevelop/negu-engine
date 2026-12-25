# ADR-0023: Promise, generadores, async/await, módulos ES e Intl aditivo

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5
- **Especificación v4.0:** secciones 1, 3, 6, 12, 16, 20 y 24 (alcance de `Intl`)

## Contexto

Con la biblioteca estándar de capa 2 (`ADR-0022`) en su lugar, faltaban los
pilares modernos de ejecución asíncrona, iteración y modularidad exigidos por
ECMAScript: `Promise`, funciones generadoras (`function*` / `yield` /
`yield*`), `async`/`await`, iteradores personalizados con `[Symbol.iterator]`,
módulos ES (`import` / `export` con *live bindings*) y una decisión explícita
sobre el alcance de `Intl` (decisión abierta en la sección 24 de la
especificación).

El núcleo debe seguir siendo `#![no_std]` + `alloc`, sin dependencias externas,
sin `unsafe` fuera de `negu-ffi`, sin acceso al sistema de archivos ni red en
el motor y bajo el invariante de que **el host controla el bucle de eventos**
(`AGENTS.md` §3.8).

## Opciones consideradas

### Opción A: integración completa de `Promise`/generadores/`async`/ESM en el núcleo + `intl` aditivo y acotado

- `Promise` reutiliza directamente la cola FIFO `VmContext.jobs` existente y
  solo ejecuta reacciones cuando el host invoca `poll_jobs`.
- `function*` y `async function` comparten una única representación
  `ObjectKind::Generator` en `negu-gc` con suspensión/reanudación de registros,
  `pc` e iteradores en `negu-vm/src/async_mod.rs`.
- Los módulos ES añaden `SectionKind::Modules` en `.nbc` v1.2 (retrocompatible
  con v1.0 y v1.1), *live bindings* sobre `UpvalueCell`, y un trait explícito
  `ModuleLoader` inyectado por el host (el acceso al sistema de archivos vive
  exclusivamente en `negu-cli` para `.mjs` y `--module`).
- `Intl` se implementa como feature Cargo aditiva `intl` (desactivada por
  defecto), `#![no_std]` + `alloc`, cero dependencias, con tablas mínimas
  integradas para `getCanonicalLocales`, `Locale`, `NumberFormat`, `Collator`
  y `PluralRules`.

### Opción B: enlazar ICU4X / CLDR completo para `Intl`

- Ofrecería cobertura regional exhaustiva, pero rompe la política de cero
  dependencias externas y añadiría megabytes al binario embebible y mayor
  complejidad en `wasm32-unknown-unknown` y perfiles Nano/Core.

### Opción C: posponer `Intl` y mantener `Promise` con bucle automático interno

- Un bucle automático violaría la regla de control del bucle de eventos por el
  host. Dejar `Intl` sin decisión impediría cerrar la sección 24 de la
  especificación.

## Decisión

Se adopta la **Opción A**:

1. **`Promise` sobre `VmContext.jobs`:** `new Promise`, `resolve`, `reject`,
   `then`, `catch`, `finally`, `Promise.all`, `Promise.race`,
   `Promise.allSettled` y `Promise.any`, enraizando sus handles en
   `FunctionData.upvalues` de las funciones host asociadas y en `RootStack`
   (`ContextRoots` / `CombinedRoots`) durante cada asignación y callback.
   Ninguna reacción se ejecuta antes de `poll_jobs`.
2. **Generadores, `async`/`await` y `[Symbol.iterator]`:** unificados bajo
   `ObjectKind::Generator` (`fn_flags::GENERATOR`, `fn_flags::ASYNC`,
   `op::YIELD`, `op::AWAIT`), con `next`/`return`/`throw`, `yield*`
   desazucarado a `for..of` + `YIELD` y soporte de iteradores personalizados en
   `for..of`.
3. **Módulos ES y `.nbc` v1.2:** nueva sección `SectionKind::Modules`, opcodes
   `EXPORT_BINDING` / `IMPORT_BINDING` (mantenidos en `dispatch_cold`),
   *live bindings* compartidos mediante `UpvalueCell`, namespace objects con
   getters en vivo y re-exportación `export *` excluyendo `default` (vía
   `last_star_import`). El verificador `.nbc` acepta v1.0, v1.1 y v1.2 y
   rechaza versiones superiores. La carga desde disco queda confinada a
   `FsModuleLoader` en `negu-cli` (`.mjs` y flag `--module`).
4. **Alcance exacto de `Intl` (cierra decisión abierta de §24):** feature
   aditiva `intl` (desactivada por defecto) propagada en `negu-builtins`,
   `negu-vm`, `negu-engine`, `negu-ffi` y `negu-cli`. Implementa en `#![no_std]`
   y sin dependencias externas:
   - `Intl.getCanonicalLocales`
   - `Intl.Locale` (`baseName`, `language`, `script`, `region`, `toString`)
   - `Intl.NumberFormat` (`format`, `resolvedOptions`, estilos básicos y moneda)
   - `Intl.Collator` (`compare`, `resolvedOptions`, sensibilidad básica)
   - `Intl.PluralRules` (`select`, `resolvedOptions`, cardinal/ordinal básico)
   **Queda explícitamente descartado** incluir tablas CLDR completas,
   `DateTimeFormat` regional completo, `Segmenter` o dependencias ICU en el
   núcleo por defecto. Si en Fase 6+ un embedder exige CLDR completo, se
   evaluará como adaptador/feature independiente con su propio ADR.

## Evidencia

Medición real de tamaño binario (`release-size` de `negu-cli`, Linux x86_64,
`rustc 1.97.1`, después de aplicar el enraizado GC completo en `async_mod.rs`):

| Variante | Tamaño `target/release-size/negu` | Delta |
|---|---:|---:|
| Base (`intl` desactivada) | `1053824` B | — |
| Con `--features intl` | `1080192` B | `+26368` B (`+2.50%`) |

Verificación ejecutada sobre el commit:

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets -- -D warnings` (default e `intl`)
- `cargo test --workspace` (default e `intl`), incluyendo
  `phase5_async_modules_intl.rs`: promesas y combinadores sobre `poll_jobs`,
  generadores + `yield*` + `[Symbol.iterator]`, `async`/`await`, módulos ES
  con *live bindings* y namespace, re-exportación `export *` excluyendo
  `default`, estrés GC forzado sobre `Promise`/`async`/`await`/`Promise.all` y
  prueba `Intl` bajo `--features intl`
- `cargo test -p negu-engine --no-default-features`
- `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`
  (con y sin `--features intl`)
- `cargo build --workspace`
- Cero líneas `source =` en `Cargo.lock` y cero `unsafe` fuera de
  `crates/negu-ffi/src/abi.rs`.

## Consecuencias

- El motor ejecuta código JavaScript moderno asíncrono y modular manteniendo
  aislamiento total de I/O, cero dependencias y control explícito del host.
- Los perfiles sin `intl` no pagan el coste de `+26368` B ni las tablas de
  localización.
- `Intl` cubre formatos/reglas esenciales con tablas mínimas integradas, no
  conformidad Unicode CLDR exhaustiva; la cobertura Test262 de las nuevas
  primitivas se medirá en `ADR-0025`.
- `.nbc` v1.2 mantiene compatibilidad total hacia atrás con v1.0 y v1.1.
