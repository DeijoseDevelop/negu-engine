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
cp "$out/release/libnegu.a" "$out/release/libnegu.$ext" "$work/lib/"
cp platforms/cmake/NeguConfig.cmake "$work/lib/cmake/Negu/"
cp platforms/tests/portable/{contract.c,control.c,control.h,CMakeLists.txt} "$work/consumer/"
cp "$(dirname "$image")"/*.nbc platforms/tests/portable/SHA256SUMS "$work/"
cd "$work"
shasum -a 256 -c SHA256SUMS
cmake -S consumer -B build -DNegu_DIR="$work/lib/cmake/Negu" -DNEGU_IMAGE="$work/control.nbc" -DNEGU_CONTRACT=ON -DNEGU_VARIANT="$variant"
cmake --build build --parallel 1
ctest --test-dir build --output-on-failure -j1
