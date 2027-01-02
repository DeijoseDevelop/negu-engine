#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
bin="$ANDROID_HOME/ndk/28.2.13676358/toolchains/llvm/prebuilt/linux-x86_64/bin"
(cd target/portable/fixtures && sha256sum -c ../../../platforms/tests/portable/SHA256SUMS)
for variant in runtime compiler; do
    out="$PWD/target/portable/android/$variant"
    dir="$out/pm6/jni/arm64-v8a"
    mkdir -p "$dir"
    "$bin/aarch64-linux-android24-clang" -std=c11 -O2 -Wall -Wextra -Werror -shared -fPIC \
        -Icrates/negu-ffi/include platforms/android/pm6/probe.c -L"$out/jni/arm64-v8a" -lnegu \
        -Wl,--no-undefined,-z,max-page-size=16384,-soname,libnegu_probe.so -o "$dir/libnegu_probe.so"
    "${GRADLE:-gradle}" --offline -p sdk/android --no-daemon --max-workers=1 -Pengine="$variant" -Ppm6 assembleDebugAndroidTest
done
