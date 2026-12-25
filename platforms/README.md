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
