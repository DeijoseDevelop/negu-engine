#!/usr/bin/env bash
# Empaqueta artefactos P0 de Negu Engine para Linux y macOS.
# Uso: ./platforms/dist/package.sh <dir-target-release> <dir-salida> [version]
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "Uso: $0 <dir-target-release> <dir-salida> [version]" >&2
  exit 1
fi

BUILD_DIR="$1"
OUT_DIR="$2"
REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="${3:-$(awk -F'"' '/^version = /{print $2; exit}' "$REPO_ROOT/Cargo.toml")}"

UNAME_S="$(uname -s)"
UNAME_M="$(uname -m)"
case "$UNAME_S" in
  Linux)
    OS_TAG="linux"
    SHARED_EXT="so"
    LIBS_PRIVATE="-lpthread -ldl -lm"
    ;;
  Darwin)
    OS_TAG="macos"
    SHARED_EXT="dylib"
    LIBS_PRIVATE="-lm"
    ;;
  *)
    echo "SO no soportado por package.sh: $UNAME_S" >&2
    exit 1
    ;;
esac

case "$UNAME_M" in
  x86_64|amd64) ARCH_TAG="x86_64" ;;
  arm64|aarch64) ARCH_TAG="aarch64" ;;
  *) ARCH_TAG="$UNAME_M" ;;
esac

PREFIX=negu
if [[ -n ${NEGU_PERFORMANCE_PROBE:-} ]]; then
  case "$OS_TAG-$ARCH_TAG" in
    linux-x86_64) backend=baseline-x64 ;;
    linux-aarch64) backend=baseline-aarch64 ;;
    *) exit 1 ;;
  esac
  [[ $("$NEGU_PERFORMANCE_PROBE" --capabilities) == "os=linux arch=$ARCH_TAG experimental=true jit_default=false backend=$backend ffi_jit=false" ]] || exit 1
  PREFIX=negu-performance-experimental
fi
PKG_NAME="${PREFIX}-${VERSION}-${OS_TAG}-${ARCH_TAG}"
STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT
PKG_ROOT="$STAGE_DIR/$PKG_NAME"

mkdir -p "$PKG_ROOT/bin" "$PKG_ROOT/lib/pkgconfig" "$PKG_ROOT/lib/cmake/Negu" "$PKG_ROOT/include" "$PKG_ROOT/share/negu/examples" "$OUT_DIR"

cp "$BUILD_DIR/negu" "$PKG_ROOT/bin/negu"
cp "$BUILD_DIR/libnegu.${SHARED_EXT}" "$PKG_ROOT/lib/libnegu.${SHARED_EXT}"
cp "$BUILD_DIR/libnegu.a" "$PKG_ROOT/lib/libnegu.a"
cp "$REPO_ROOT/crates/negu-ffi/include/negu.h" "$PKG_ROOT/include/negu.h"
cp "$REPO_ROOT/sdk/cpp/include/negu.hpp" "$PKG_ROOT/include/negu.hpp"
cp "$REPO_ROOT/sdk/c/examples/lifecycle.c" "$PKG_ROOT/share/negu/examples/lifecycle.c"
cp "$REPO_ROOT/sdk/cpp/examples/lifecycle.cpp" "$PKG_ROOT/share/negu/examples/lifecycle.cpp"
cp "$REPO_ROOT/sdk/c/examples/interop.c" "$PKG_ROOT/share/negu/examples/interop.c"
cp "$REPO_ROOT/sdk/cpp/examples/interop.cpp" "$PKG_ROOT/share/negu/examples/interop.cpp"
cp "$REPO_ROOT/platforms/cmake/NeguConfig.cmake" "$PKG_ROOT/lib/cmake/Negu/NeguConfig.cmake"
cp "$REPO_ROOT/README.md" "$PKG_ROOT/README.md"

if [[ $PREFIX == negu-performance-experimental ]]; then
  cp "$NEGU_PERFORMANCE_PROBE" "$PKG_ROOT/bin/negu-performance"
  cp "$REPO_ROOT/docs/performance.md" "$PKG_ROOT/PERFORMANCE.md"
fi

sed \
  -e "s|@PREFIX@|/usr/local|g" \
  -e "s|@VERSION@|${VERSION}|g" \
  -e "s|@LIBS_PRIVATE@|${LIBS_PRIVATE}|g" \
  "$REPO_ROOT/platforms/pkg-config/negu.pc.in" > "$PKG_ROOT/lib/pkgconfig/negu.pc"

TAR_PATH="$(cd "$OUT_DIR" && pwd)/${PKG_NAME}.tar.gz"
tar -C "$STAGE_DIR" -czf "$TAR_PATH" "$PKG_NAME"

(
  cd "$OUT_DIR"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${PKG_NAME}.tar.gz" > SHA256SUMS.txt
  else
    shasum -a 256 "${PKG_NAME}.tar.gz" > SHA256SUMS.txt
  fi
)

echo "Paquete generado: $TAR_PATH"
