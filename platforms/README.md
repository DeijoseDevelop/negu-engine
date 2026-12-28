# Plataformas P0 y distribución (`ADR-0019`)

Este directorio contiene la integración de consumo y empaquetado de Negu Engine
para la matriz P0 (**Linux x86_64**, **Windows x86_64 MSVC** y **macOS
aarch64/x86_64**). El acceso a archivos del CLI permanece en `negu-cli`, nunca
en el núcleo `#![no_std]`.

## Contenido

- `pkg-config/negu.pc.in` — plantilla `pkg-config` para consumo en Linux/macOS.
- `cmake/NeguConfig.cmake` — targets CMake relocalizables `Negu::negu`
  (dinámica) y `Negu::negu_static` (estática con `NEGU_STATIC`).
- `dist/package.sh` — genera `negu-<version>-<os>-<arch>.tar.gz` y
  `SHA256SUMS.txt` en Linux y macOS.
- `dist/package.ps1` — genera `negu-<version>-windows-<arch>.zip` y
  `SHA256SUMS.txt` en Windows (MSVC).
- `dist/verify-package.sh` — verifica el tarball desempaquetado fuera del árbol
  fuente (SHA-256, CLI, símbolos exportados, `pkg-config`, `CMake` y cliente ABI
  heredado 1.0/1.1).

## Qué incluye cada paquete y qué herramientas exige

| Artefacto / modo | Contenido incluido | Herramientas externas exigidas |
| --- | --- | --- |
| Paquete P0 base (`negu-<ver>-<os>-<arch>`) | `bin/negu`, `lib/libnegu.{so,dylib,dll}`, `lib/libnegu.a`/`negu.lib`, `include/negu.h`, `include/negu.hpp`, `lib/pkgconfig/negu.pc`, `lib/cmake/Negu/NeguConfig.cmake`, `share/negu/examples/lifecycle.{c,cpp}`, `README.md`. | Ninguna en tiempo de ejecución (más allá de `libc`/`libm`/`pthread` del SO). |
| Consumo C11 / C++17 | Cabeceras `negu.h` / `negu.hpp` + `libnegu`. | Compilador C11/C++17 (`gcc`/`clang`/`MSVC`); opcionalmente `pkg-config` o `cmake`. |
| SDK Python 3 (`sdk/python/`) | Wrapper puro `ctypes` (no empaquetado en el tarball P0). | Python 3.9+ y `libnegu.{so,dylib,dll}` accesible vía `NEGU_LIB_PATH`. |
| SDK Go (`sdk/go/`) | Módulo Go `cgo` (no empaquetado en el tarball P0). | Go 1.22+, compilador C (`cgo`), `negu.h` y `libnegu`. |
| Backend AOT opcional (`backends/negu-aot/`) | Workspace separado (NO incluido en el paquete P0 ni en perfiles base). | LLVM por defecto: `clang` + enlazador C. Alternativa `--backend cranelift`: solo enlazador C (compila Cranelift al construir `negu-aot`). |

## Empaquetado local

```sh
cargo build --release -p negu-cli -p negu-ffi
./platforms/dist/package.sh target/release dist/
```

En Windows (PowerShell):

```powershell
cargo build --release -p negu-cli -p negu-ffi
.\platforms\dist\package.ps1 -BuildDir target\release -OutDir dist
```

## Consumo desde C / CMake / pkg-config

```sh
# Con pkg-config sobre un paquete desempaquetado en $NEGU_PREFIX
PKG_CONFIG_PATH="$NEGU_PREFIX/lib/pkgconfig" \
  pkg-config --define-variable=prefix="$NEGU_PREFIX" --cflags --libs negu

# Con enlace directo
cc -std=c11 -I"$NEGU_PREFIX/include" app.c \
  -L"$NEGU_PREFIX/lib" -Wl,-rpath,"$NEGU_PREFIX/lib" -lnegu -lpthread -lm
```

En CMake:

```cmake
list(APPEND CMAKE_PREFIX_PATH "${NEGU_PREFIX}/lib/cmake/Negu")
find_package(Negu REQUIRED)
target_link_libraries(app PRIVATE Negu::negu) # o Negu::negu_static
```
