# ADR-0024: ABI C 1.1.0 retrocompatible y SDKs oficiales C++17 y Python 3

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 5
- **Especificación v4.0:** secciones 15, 17, 18, 20 y 24 (versionado de ABI C)

## Contexto

La ABI C `1.0.0` definida en `ADR-0017` no exponía `BigInt`, no permitía
seleccionar el nivel de ejecución (`T0` vs. `T1`) ni el presupuesto de ICs
(`ic_budget_bytes`) desde el host, ni informaba si la biblioteca había sido
compilada con la feature aditiva `intl` (`ADR-0023`). Además, la Fase 5 exige
ofrecer SDKs oficiales ergonómicos más allá de C puro sin romper la política de
cero dependencias externas del núcleo ni la compatibilidad binaria con
llamadores ABI `1.0.0`.

## Opciones consideradas

### Opción A: subida MINOR (`1.0.0 -> 1.1.0`) retrocompatible + SDKs finos sobre `libnegu`

- Mantener el prefijo binario exacto de `NeguEngineConfig` v1.0.0 y añadir
  `execution_tier`, `reserved2` e `ic_budget_bytes` al final.
- Validar `struct_size` leyendo únicamente los primeros 4 bytes antes de
  deserializar `NeguEngineConfigV10` o `NeguEngineConfig` (evitando lectura
  fuera de límites / UB en llamadores antiguos).
- Añadir `NEGU_VAL_BIGINT = 7` antes de `NEGU_VAL_INVALID = 255` y exportar
  `bool negu_has_intl(void)`.
- Construir el SDK C++17 como cabecera única RAII (`sdk/cpp/include/negu.hpp`)
  y el SDK Python 3 sobre `ctypes` de la biblioteca estándar
  (`sdk/python/negu/`).

### Opción B: romper ABI (`2.0.0`) y reescribir bindings nativos con PyO3 / cxx

- Añade dependencias externas (`pyo3`, `cxx`), acopla los SDKs a la versión de
  compilador Rust/Python y rompe binarios enlazados contra `libnegu` `1.0.0`.

### Opción C: posponer evolución de ABI y SDKs a Fase 6

- Impediría inspeccionar `BigInt`, conmutar T0/T1 o consultar `intl` desde C y
  dejaría incompleta la puerta de salida de Fase 5.

## Decisión

Se adopta la **Opción A**:

1. **ABI C `1.1.0` (`crates/negu-ffi/`):**
   - `NEGU_ABI_VERSION_MINOR = 1` (`0x01010000`).
   - `NeguValueKind::BigInt` (`NEGU_VAL_BIGINT = 7`) mapeado desde
     `Value::is_bigint()`.
   - Constantes `NEGU_TIER_T0 = 0u` y `NEGU_TIER_T1 = 1u`.
   - `NeguEngineConfig` añade al final `execution_tier`, `reserved2` e
     `ic_budget_bytes`.
   - `NeguEngineConfigV10` congela el layout `1.0.0`; `negu_engine_new` lee
     solo `struct_size: u32` con `ptr::read` y ramifica entre `size_of::<V10>`
     y `size_of::<V11>`, rechazando cualquier otro tamaño con
     `NEGU_ERR_INVALID_ARG` sin leer fuera de límites.
   - `negu_has_intl()` informa `cfg!(feature = "intl")`.
   - Todo `unsafe` sigue confinado exclusivamente en `crates/negu-ffi/src/abi.rs`.
2. **SDK C++17 header-only (`sdk/cpp/`):** clases RAII move-only
   `negu::Engine`, `negu::Context`, `negu::Module`, `negu::InterruptHandle`,
   `negu::Value` y `negu::Error`, callbacks nativos con `std::function`,
   finalizador automático y captura de excepciones C++ en la frontera `extern "C"`.
3. **SDK Python 3 (`sdk/python/`):** paquete puro `ctypes` sin dependencias
   externas, auto-descubrimiento de `libnegu` (`NEGU_LIB_PATH` o `target/*`),
   liberación garantizada de `NeguBuffer` en `try/finally`, retención de
   callbacks Python durante la vida del contexto y traducción de códigos de
   estado a `NeguError`.
4. **Integración continua y documentación:** `sdk/README.md` y pasos de
   verificación para `intl`, C++17 (dinámica y estática) y Python 3 en
   `.github/workflows/ci.yml`.

## Evidencia

Verificación ejecutada en Linux x86_64 (`rustc 1.97.1`, `g++ 15.2.0`,
`python3 3.14.4`):

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace`
- `cargo test -p negu-ffi --no-default-features`
- `cargo test -p negu-ffi --features intl`
- `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`
- `cargo check -p negu-ffi --target x86_64-pc-windows-msvc`
- `cargo build --workspace` y `cargo build --release -p negu-ffi`
- Arnés C11 (`-Wall -Wextra -Werror -std=c11`, dinámica y estática):
  `c_abi: ok` (incluye compatibilidad `NeguEngineConfigV10`, rechazo de tamaño
  intermedio, `NEGU_TIER_T0`, `NEGU_VAL_BIGINT` y `Promise` + `negu_poll_jobs`).
- Arnés C++17 (`-Wall -Wextra -Werror -std=c++17`, dinámica y estática):
  `cpp_sdk_test: ok`.
- Pruebas Python 3 (`unittest`): `3/3 ok` (`0.003s`).

## Consecuencias

- Los consumidores compilados contra ABI `1.0.0` siguen funcionando sin
  recompilar ni riesgo de UB al pasar `NeguEngineConfig` v1.0.
- C++17 y Python 3 disponen de SDKs oficiales cero-dependencias sobre la misma
  ABI auditada.
- Nuevas ampliaciones compatibles de `NeguEngineConfig` deberán repetir el
  mismo patrón de lectura inicial de `struct_size`.
