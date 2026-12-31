#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Darwin ]] || { echo 'Requiere macOS y Xcode' >&2; exit 1; }
test -s target/portable/fixtures/control.nbc
variant=${1:-runtime}
case "$variant" in
    runtime) features=(--no-default-features) ;;
    compiler) features=() ;;
    *) exit 2 ;;
esac
export IPHONEOS_DEPLOYMENT_TARGET=16.0 MACOSX_DEPLOYMENT_TARGET=14.0
out="$PWD/target/portable/apple/$variant"
mkdir -p "$out/include"
cp crates/negu-ffi/include/negu.h "$out/include/"
echo 'module CNegu { header "negu.h" export * }' > "$out/include/module.modulemap"
{ git rev-parse HEAD; rustc -Vv; xcodebuild -version; } > "$out/toolchain.txt"
args=()
for triple in aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin; do
    cargo rustc --crate-type staticlib --locked --release -p negu-ffi --target "$triple" --target-dir "$out/rust" "${features[@]}"
    lib="$out/rust/$triple/release/libnegu.a"
    xcrun lipo "$lib" -verify_arch arm64
    args+=(-library "$lib" -headers "$out/include")
done
stage=$(mktemp -d "$out/stage.XXXXXXXX")
xcodebuild -create-xcframework "${args[@]}" -output "$stage/Negu.xcframework"
ditto -c -k --keepParent "$stage/Negu.xcframework" "$stage/Negu.xcframework.zip"
mv "$stage/Negu.xcframework.zip" "$out/"
swift package compute-checksum "$out/Negu.xcframework.zip"
cp -R sdk/swift/Sources sdk/swift/Tests sdk/swift/Package.swift "$stage/"
mkdir -p "$stage/Sources/PortableControl/include"
cp platforms/tests/portable/control.{c,h} "$stage/Sources/PortableControl/"
mv "$stage/Sources/PortableControl/control.h" "$stage/Sources/PortableControl/include/"
cp -R target/portable/fixtures "$stage/Tests/NeguTests/Fixtures"
printf %s "$variant" > "$stage/Tests/NeguTests/Fixtures/variant.txt"
swift test --package-path "$stage" --jobs 1
echo "Paquete SwiftPM local: $stage"
