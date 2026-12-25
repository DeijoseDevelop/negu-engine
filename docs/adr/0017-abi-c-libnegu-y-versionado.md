# ADR-0017: ABI C estable (`libnegu`, `negu.h`) y política de versionado

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 4
- **Especificación v4.0:** §§16, 17, 19, 20, 24

## Contexto

La puerta de salida de la Fase 4 y la decisión abierta *Versionado de la ABI C
(`libnegu`)* de la especificación §24 requieren una frontera C estable que
permita embeber Negu Engine desde C, C++, Go, Python o Swift sin exponer
estructuras internas de Rust ni direcciones físicas de objetos del heap
(`AGENTS.md` §9), capturando todo pánico en la frontera (`AGENTS.md` §8) y
manteniendo `unsafe` estrictamente aislado.

## Opciones consideradas

### Opción A: ABI C opaca escrita a mano (`negu.h`), SemVer independiente y patrón baton

- Cabecera única C11/C++ (`crates/negu-ffi/include/negu.h`) sin herramientas ni
  dependencias externas (`cbindgen`/`libc`).
- Versionado SemVer propio de la ABI (`NEGU_ABI_VERSION_MAJOR/MINOR/PATCH = 1.0.0`),
  desacoplado de la versión del workspace Rust, más campo `struct_size` al
  inicio de structs extensibles (`NeguEngineConfig`, `NeguHeapStats`).
- `NeguValue { uint64_t bits; }` reutiliza `Compact64` (handles indexados de
  32 bits, nunca punteros físicos) validado en la entrada con
  `Value::from_raw_bits_checked` (rechaza `UNINITIALIZED`, `HOLE` y tags
  desconocidos).
- `ContextHandle` usa `&ContextHandle` + `Cell<Option<Box<VmContext>>>` +
  `Cell<*mut VmContext>` (patrón baton) para eliminar por construcción el
  aliasing UB en reentrada `JS -> C -> JS`.
- `#[allow(unsafe_code)]` y cada bloque `unsafe` (con `// SAFETY:`) se confinan
  únicamente a `crates/negu-ffi/src/abi.rs`; `state.rs` y el resto del
  workspace conservan `unsafe_code = "deny"`.

### Opción B: generar `negu.h` con `cbindgen` y usar `&mut ContextHandle`

- Añade una dependencia de build externa (contra la política actual de cero
  dependencias en `Cargo.lock`).
- Crear `&mut ContextHandle` sobre `*mut NeguContext` a través de una llamada
  que dispara un callback C que recibe el mismo `*mut NeguContext` viola
  Stacked Borrows / Tree Borrows (UB).

### Opción C: atar el número de versión de la ABI a `Cargo.toml`

- Un bump menor o mayor de crates internos de Rust forzaría innecesariamente a
  romper o recompilar consumidores C cuya ABI binaria no cambió.

## Decisión

Se adopta la **Opción A**:

1. **Política de versionado ABI (`1.0.0`):** `MAJOR` solo sube ante cambios
   incompatibles en firmas, enums existentes o layouts; `MINOR` añade símbolos o
   campos al final de structs con `struct_size`; `PATCH` corrige errores sin
   alterar la ABI.
2. **Propiedad y concurrencia:** `NeguEngine*`, `NeguModule*` y
   `NeguInterruptHandle*` son `Send + Sync` (atómicos/inmutables);
   `NeguContext*` es afín estrictamente al hilo creador (`NEGU_ERR_WRONG_THREAD`)
   y rechaza auto-liberación dentro de un callback (`NEGU_ERR_REENTRANT_FREE`).
3. **Separabilidad del compilador:** `negu-ffi` expone feature aditiva
   `compiler` (activa por defecto). Sin ella, `negu_has_compiler()` devuelve
   `false` y `negu_compile_nbc`/`negu_eval` devuelven `NEGU_ERR_COMPILER_DISABLED`,
   mientras `negu_module_load_nbc` y `negu_run_module` ejecutan `.nbc` verificado.
4. **Aislamiento de memoria y pánicos:** todo buffer devuelto usa
   `negu_free_buffer` (con `\0` garantizado en buffers UTF-8) y todo entrypoint
   envuelve su cuerpo en `catch_unwind` devolviendo `NEGU_ERR_PANIC` ante un
   pánico.
5. **Crate types:** `cdylib`, `staticlib` y `rlib` (para pruebas de integración
   Rust), con `NEGU_API` / `NEGU_STATIC` / `NEGU_BUILDING_DLL` en `negu.h`.

Se cierra la decisión abierta *Versionado de la ABI C (`libnegu`)* en
`AGENTS.md` §4.

## Evidencia

Arnés real C11 (`crates/negu-ffi/tests/c_abi.c`, compilado con
`-Wall -Wextra -Werror -std=c11`) enlazado contra **ambas** bibliotecas
(`libnegu.so` y `libnegu.a`) verificando:

- Versión ABI `1.0.0`, `struct_size`, rechazo de `NULL` y sentinels.
- `negu_eval`, closures, excepciones con `negu_context_last_error` y
  `negu_free_buffer`.
- `negu_compile_nbc` → `negu_module_load_nbc` → `negu_module_disassemble` →
  `negu_run_module`.
- Compartición de `NeguModule*` entre 2 hilos OS y rechazo
  `NEGU_ERR_WRONG_THREAD`.
- Callback C reentrante (`JS -> C -> GC + negu_call(JS) -> C`),
  `NEGU_ERR_REENTRANT_FREE` y ejecución exacta de `NeguFinalizerFn` al liberar
  el contexto.
- Cola de jobs FIFO (`negu_enqueue_job`/`negu_poll_jobs`/`NEGU_ERR_JOB_QUEUE_FULL`).
- Cancelación asíncrona `negu_interrupt` rompiendo `try { while (true) {} } catch`
  y recuperación tras `negu_interrupt_clear`.
- `NEGU_ERR_BUDGET_EXCEEDED`, `NEGU_ERR_STACK_OVERFLOW`, `NEGU_ERR_OOM` y
  `negu_context_heap_stats`.

Adicionalmente, `cargo check -p negu-engine -p negu-ffi --target x86_64-pc-windows-msvc`
verifica portabilidad sin APIs exclusivas de Unix, y
`cargo test -p negu-ffi --no-default-features` verifica el perfil sin
compilador.

## Consecuencias

- Habilita SDKs multi-lenguaje (Python, Go, C++, Swift) y empaquetado P0 sobre
  una ABI documentada, versionada y sin dependencias externas.
- Los perfiles de distribución de `libnegu` deben compilarse con `panic = "unwind"`
  (no `panic = "abort"`) para preservar la captura `catch_unwind` → `NEGU_ERR_PANIC`.
- Cualquier futura extensión de `NeguEngineConfig` o `NeguHeapStats` solo puede
  añadir campos al final manteniendo la validación por `struct_size`.
