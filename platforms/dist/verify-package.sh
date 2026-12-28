#!/usr/bin/env bash
# Verifica un paquete desempaquetado completamente fuera del árbol fuente (K5):
# checksum SHA-256, CLI, símbolos exportados, pkg-config (dinámico y estático),
# CMake (Negu::negu y Negu::negu_static, C y C++) y cliente ABI heredado 1.0/1.1.
set -euo pipefail

if [ "$#" -lt 1 ]; then
  echo "Uso: $0 <paquete.tar.gz> [legacy_abi_client.c]" >&2
  exit 1
fi

TARBALL="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
DIST_DIR="$(dirname "$TARBALL")"
LEGACY_SRC="${2:-}"
if [ -n "$LEGACY_SRC" ]; then
  LEGACY_SRC="$(cd "$(dirname "$LEGACY_SRC")" && pwd)/$(basename "$LEGACY_SRC")"
fi

STAGE="$(mktemp -d /tmp/negu_pkg_verify_XXXXXX)"
trap 'rm -rf "$STAGE"' EXIT

echo "[verify-pkg] SHA-256"
if [ -f "$DIST_DIR/SHA256SUMS.txt" ]; then
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$DIST_DIR" && sha256sum -c SHA256SUMS.txt)
  else
    (cd "$DIST_DIR" && shasum -a 256 -c SHA256SUMS.txt)
  fi
fi

tar -xzf "$TARBALL" -C "$STAGE"
PREFIX="$(find "$STAGE" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
echo "[verify-pkg] PREFIX=$PREFIX"

if [[ $(basename "$PREFIX") == negu-performance-experimental-* ]]; then
  probe="$PREFIX/bin/negu-performance"
  "$probe" --capabilities
  "$probe" | grep -Fx 'result=42 native_entries=0 deopts=0 reason=disabled'
  "$probe" --jit | grep -Fx 'result=42 native_entries=1 deopts=0 reason=none'
  cc -std=c11 -Wall -Wextra -Werror -I"$PREFIX/include" crates/negu-ffi/tests/c_abi.c \
    -L"$PREFIX/lib" -Wl,-rpath,"$PREFIX/lib" -lnegu -pthread -lm -o "$STAGE/abi"
  "$STAGE/abi"
else
  test ! -e "$PREFIX/bin/negu-performance"
fi
cd "$STAGE"

echo "[verify-pkg] CLI instalado"
"$PREFIX/bin/negu" --version
"$PREFIX/bin/negu" --profiles | head -n 6
printf 'print(20 + 22);\n' > "$STAGE/hello.js"
test "$("$PREFIX/bin/negu" run "$STAGE/hello.js")" = "42"
"$PREFIX/bin/negu" build "$STAGE/hello.js" --target bytecode --strip-debug -o "$STAGE/hello.nbc"
"$PREFIX/bin/negu" inspect "$STAGE/hello.nbc" >/dev/null
test "$("$PREFIX/bin/negu" run "$STAGE/hello.nbc")" = "42"

echo "[verify-pkg] Símbolos exportados"
if [ -f "$PREFIX/lib/libnegu.so" ]; then
  LIB_SHARED="$PREFIX/lib/libnegu.so"
  nm -D --defined-only "$LIB_SHARED" | awk '$2=="T" {print $3}' | sort -u > "$STAGE/syms.txt"
elif [ -f "$PREFIX/lib/libnegu.dylib" ]; then
  LIB_SHARED="$PREFIX/lib/libnegu.dylib"
  nm -gU "$LIB_SHARED" | awk '{sub(/^_/,"",$3); print $3}' | sort -u > "$STAGE/syms.txt"
else
  echo "no se encontró biblioteca dinámica en $PREFIX/lib" >&2
  exit 1
fi
echo "[verify-pkg] total símbolos T exportados: $(wc -l < "$STAGE/syms.txt")"
for sym in \
  negu_abi_version negu_version_string negu_has_compiler negu_has_intl \
  negu_config_default negu_engine_new negu_engine_free \
  negu_compile_nbc negu_module_load_nbc negu_module_free \
  negu_context_new negu_context_free negu_eval negu_run_module negu_poll_jobs \
  negu_interrupt_handle_new negu_interrupt negu_interrupt_clear negu_interrupt_handle_free \
  negu_compiled_capabilities negu_context_capabilities negu_module_ref_count \
  negu_module_install negu_program_invoke negu_program_uninstall \
  negu_context_last_error_info negu_context_clear_error; do
  grep -qx "$sym" "$STAGE/syms.txt" || { echo "FALTA símbolo exportado: $sym" >&2; exit 1; }
done
if grep -Ev '^negu_gc_collect$' "$STAGE/syms.txt" | grep -E '^(negu_vm|negu_gc|negu_compiler)'; then
  echo "ERROR: símbolos internos filtrados en la biblioteca dinámica" >&2
  exit 1
fi

echo "[verify-pkg] pkg-config dinámico y estático"
export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig"
CFLAGS_DYN="$(pkg-config --define-variable=prefix="$PREFIX" --cflags negu)"
LIBS_DYN="$(pkg-config --define-variable=prefix="$PREFIX" --libs negu)"
LIBS_ST="$(pkg-config --define-variable=prefix="$PREFIX" --static --libs negu)"
# shellcheck disable=SC2086
cc -Wall -Wextra -Werror -std=c11 $CFLAGS_DYN "$PREFIX/share/negu/examples/lifecycle.c" \
  $LIBS_DYN -Wl,-rpath,"$PREFIX/lib" -pthread -o "$STAGE/c_life_pc_dyn"
"$STAGE/c_life_pc_dyn"
# shellcheck disable=SC2086
cc -Wall -Wextra -Werror -std=c11 -DNEGU_STATIC $CFLAGS_DYN "$PREFIX/share/negu/examples/lifecycle.c" \
  "$PREFIX/lib/libnegu.a" -lpthread -ldl -lm -o "$STAGE/c_life_pc_static"
"$STAGE/c_life_pc_static"
echo "[verify-pkg] pkg-config --static --libs negu: $LIBS_ST"

echo "[verify-pkg] CMake (Negu::negu C/C++ y Negu::negu_static C)"
mkdir -p "$STAGE/cmake_app"
cat > "$STAGE/cmake_app/CMakeLists.txt" <<EOF
cmake_minimum_required(VERSION 3.16)
project(negu_pkg_consumer LANGUAGES C CXX)
set(CMAKE_C_STANDARD 11)
set(CMAKE_CXX_STANDARD 17)
find_package(Negu REQUIRED)
add_executable(c_dyn "$PREFIX/share/negu/examples/lifecycle.c")
target_link_libraries(c_dyn PRIVATE Negu::negu pthread)
add_executable(c_static "$PREFIX/share/negu/examples/lifecycle.c")
target_link_libraries(c_static PRIVATE Negu::negu_static)
add_executable(cpp_dyn "$PREFIX/share/negu/examples/lifecycle.cpp")
target_link_libraries(cpp_dyn PRIVATE Negu::negu pthread)
EOF
cmake -S "$STAGE/cmake_app" -B "$STAGE/cmake_build" -DCMAKE_PREFIX_PATH="$PREFIX/lib/cmake/Negu" >/dev/null
cmake --build "$STAGE/cmake_build" -j 1 >/dev/null
"$STAGE/cmake_build/c_dyn"
"$STAGE/cmake_build/c_static"
"$STAGE/cmake_build/cpp_dyn"

if [ -n "$LEGACY_SRC" ]; then
  echo "[verify-pkg] Cliente ABI heredado 1.0/1.1 contra biblioteca instalada"
  cc -Wall -Wextra -Werror -std=c11 "$LEGACY_SRC" \
    -L"$PREFIX/lib" -Wl,-rpath,"$PREFIX/lib" -lnegu -lpthread -lm -o "$STAGE/legacy_dyn"
  "$STAGE/legacy_dyn"
  cc -Wall -Wextra -Werror -std=c11 "$LEGACY_SRC" \
    "$PREFIX/lib/libnegu.a" -lpthread -ldl -lm -o "$STAGE/legacy_static"
  "$STAGE/legacy_static"
fi

echo "[verify-pkg] OK"
