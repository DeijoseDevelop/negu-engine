# ADR-0019: Soporte P0 (Linux, Windows, macOS), empaquetado y cierre de Fase 4

- **Estado:** aceptado
- **Fecha:** 2026-12-25
- **Fase del roadmap:** 4
- **Especificación v4.0:** §§16, 17, 22, 23

## Contexto

La puerta de salida de la Fase 4 requiere empaquetado reproducible y
verificación continua sobre la matriz P0 (**Linux x86_64**, **Windows x86_64
MSVC** y **macOS aarch64/x86_64**), incluyendo integración estándar para
consumidores C/C++ (`pkg-config`, `CMake`) y compilación/ejecución del arnés
C11 `c_abi.c` sobre el artefacto distribuible en cada plataforma.

## Opciones consideradas

### Opción A: scripts nativos mínimos (`package.sh` / `package.ps1`) + `pkg-config` + `NeguConfig.cmake`

- Cero dependencias externas en empaquetado (solo `tar`/`sha256sum`/`shasum` y
  PowerShell `Compress-Archive`/`Get-FileHash`).
- `negu.pc.in` y `NeguConfig.cmake` relocalizables, compatibles con
  `Negu::negu` (dinámica) y `Negu::negu_static` (estática con `NEGU_STATIC`).
- Workflows separados: `ci.yml` (matriz P0 en push/PR) y `release.yml`
  (publicación en tags `v*` o `workflow_dispatch`), compilando siempre con
  `--release` (`panic = "unwind"`) para preservar `catch_unwind` en `libnegu`.

### Opción B: empaquetador externo (cargo-dist / Nix / CPack)

- Introduce herramientas externas y acoplamiento de release antes de estabilizar
  Fase 5+.

## Decisión

Se adopta la **Opción A**:

1. Añadir `platforms/pkg-config/negu.pc.in`, `platforms/cmake/NeguConfig.cmake`,
   `platforms/dist/package.sh` y `platforms/dist/package.ps1`.
2. Actualizar `.github/workflows/ci.yml` con jobs `verify-linux`,
   `verify-windows` (MSVC `cl.exe`) y `verify-macos` (`clang`), y añadir
   `.github/workflows/release.yml` para la matriz `linux-x86_64`,
   `windows-x86_64`, `macos-aarch64` y `macos-x86_64`.
3. Cerrar formalmente la Fase 4 con `AGENTS.md` §2 y `README.md` actualizados
   (sin atribuir características de Fase 5+ ni conformidad ECMAScript completa).

## Evidencia

Verificado localmente en Linux x86_64 (`rustc 1.97.1`):

- `./platforms/dist/package.sh target/release /tmp/negu-dist-verify` genera el
  tarball y `SHA256SUMS.txt` válidos.
- `PKG_CONFIG_PATH` + `pkg-config --define-variable=prefix=... --cflags --libs negu`
  resuelve cabecera y biblioteca desde el paquete desempaquetado.
- `crates/negu-ffi/tests/c_abi.c` compilado con `-Wall -Wextra -Werror -std=c11`
  exclusivamente contra el paquete desempaquetado ejecuta y devuelve `c_abi: ok`.
- `cargo check -p negu-engine -p negu-ffi --target x86_64-pc-windows-msvc`
  confirma compatibilidad del código Rust con Windows MSVC.
- `cargo check -p negu-engine --no-default-features --target wasm32-unknown-unknown`
  confirma el invariante `#![no_std] + alloc`.

> **Nota honesta:** los jobs nativos `verify-windows` y `verify-macos` quedan
> listos en GitHub Actions; su primera ejecución real ocurrirá al hacer push
> al repositorio remoto.

## Consecuencias

- Cualquier consumidor C/C++ puede integrar `libnegu` vía tarball/zip,
  `pkg-config` o `CMake` sin toolchain de Rust.
- La Fase 4 queda cerrada (`ADR-0016`..`ADR-0019`), habilitando el inicio de la
  Fase 5 (conformidad moderna: `RegExp`, `Promise`, `Map`/`Set`, `BigInt`,
  `Proxy`, módulos ES en runtime, T1 adaptativo y SDKs multi-lenguaje).
