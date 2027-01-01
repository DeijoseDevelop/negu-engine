#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
variant=${1:-runtime}
case "$variant" in
    runtime) features=(--no-default-features) ;;
    compiler) features=() ;;
    *) exit 2 ;;
esac
out="$PWD/target/portable/desktop/$variant"
image="$PWD/target/portable/fixtures/control.nbc"
test -s "$image"
cargo build --locked -p negu-ffi --release --target-dir "$out" "${features[@]}"
case "$(uname -s)" in
    Linux) ext=so ;;
    Darwin) ext=dylib ;;
    *) exit 2 ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{include,lib/cmake/Negu,consumer}
cp crates/negu-ffi/include/negu.h "$work/include/"
cp sdk/cpp/include/negu.hpp "$work/include/"
cp "$out/release/libnegu.a" "$out/release/libnegu.$ext" "$work/lib/"
cp platforms/cmake/NeguConfig.cmake "$work/lib/cmake/Negu/"
cp platforms/tests/portable/{contract.c,control.c,control.h,CMakeLists.txt,interop.c,cpp_interop.cpp} "$work/consumer/"
cp sdk/c/examples/interop.c "$work/consumer/c_interop_example.c"
cp sdk/cpp/examples/interop.cpp "$work/consumer/cpp_interop_example.cpp"
cp "$(dirname "$image")"/*.nbc platforms/tests/portable/SHA256SUMS "$work/"
cd "$work"
shasum -a 256 -c SHA256SUMS
cmake -S consumer -B build -DNegu_DIR="$work/lib/cmake/Negu" -DNEGU_IMAGE="$work/control.nbc" -DNEGU_CONTRACT=ON -DNEGU_VARIANT="$variant"
cmake --build build --parallel 1
ctest --test-dir build --output-on-failure -j1
# Consumidores C11 y C++17 fuera del árbol: dinámicos y estáticos.
for link in dynamic static; do
    if [[ $link == dynamic ]]; then
        libs=(-L"$work/lib" -lnegu -Wl,-rpath,"$work/lib")
    else
        libs=("$work/lib/libnegu.a")
    fi
    cc -std=c11 -Wall -Wextra -Werror -I"$work/include" "$work/consumer/interop.c" "${libs[@]}" -lpthread -lm -ldl -o "$work/interop_$link"
    NEGU_FIXTURES="$work" "$work/interop_$link" "$work"
    c++ -std=c++17 -Wall -Wextra -Werror -I"$work/include" "$work/consumer/cpp_interop.cpp" "${libs[@]}" -lpthread -lm -ldl -o "$work/cpp_interop_$link"
    "$work/cpp_interop_$link" "$work"
    if [[ $variant == compiler ]]; then
        cc -std=c11 -Wall -Wextra -Werror -I"$work/include" "$work/consumer/c_interop_example.c" "${libs[@]}" -lpthread -lm -ldl -o "$work/c_example_$link"
        "$work/c_example_$link"
        c++ -std=c++17 -Wall -Wextra -Werror -I"$work/include" "$work/consumer/cpp_interop_example.cpp" "${libs[@]}" -lpthread -lm -ldl -o "$work/cpp_example_$link"
        "$work/cpp_example_$link"
    fi
done
