#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
variant=${1:-runtime}
case "$variant" in
    runtime) features=(--no-default-features) ;;
    compiler) features=() ;;
    *) exit 2 ;;
esac
ndk="${ANDROID_HOME:?}/ndk/28.2.13676358"
bin="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin"
out="$PWD/target/portable/android/$variant"
test -x "$bin/llvm-readelf"
test -s target/portable/fixtures/control.nbc
(cd target/portable/fixtures && sha256sum -c ../../../platforms/tests/portable/SHA256SUMS)
mkdir -p "$out"
{ git rev-parse HEAD; rustc -Vv; "$bin/clang" --version; cat "$ndk/source.properties"; } > "$out/toolchain.txt"
for abi in arm64-v8a x86_64; do
    case "$abi" in
        arm64-v8a) triple=aarch64-linux-android; machine=AArch64 ;;
        x86_64) triple=x86_64-linux-android; machine=X86-64 ;;
    esac
    cc="$bin/${triple}24-clang"
    key=${triple^^}
    dir="$out/jni/$abi"
    mkdir -p "$dir"
    cargo tree --locked -p negu-ffi "${features[@]}" -e normal,build,features --target "$triple" > "$out/$abi.features"
    if grep -Eq 'jit-hooks|negu-jit|negu-aot|aot-hooks' "$out/$abi.features"; then exit 1; fi
    env "CARGO_TARGET_${key//-/_}_LINKER=$cc" RUSTFLAGS="-C debuginfo=1 -C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-soname,libnegu.so" \
        cargo build --locked -p negu-ffi --release --target "$triple" --target-dir "$out/rust" "${features[@]}"
    cp "$out/rust/$triple/release/libnegu.so" "$dir/"
    "$cc" -std=c11 -Wall -Wextra -Werror -shared -fPIC -O2 -gline-tables-only -Icrates/negu-ffi/include \
        platforms/android/bridge.c platforms/android/session.c platforms/tests/portable/control.c -L"$dir" -lnegu \
        -Wl,--no-undefined,-z,max-page-size=16384,-soname,libnegu_jni.so -o "$dir/libnegu_jni.so"
    mkdir -p "$out/symbols/$abi"
    for so in "$dir"/*.so; do
        "$bin/llvm-objcopy" --only-keep-debug "$so" "$out/symbols/$abi/$(basename "$so").dbg"
        report="$out/$abi-$(basename "$so").elf"
        "$bin/llvm-readelf" -h -l -d -W "$so" > "$report"
        grep -E "Machine:.*$machine" "$report"
        python3 platforms/android/check_alignment.py "$report"
    done
    grep -F '[libnegu.so]' "$out/$abi-libnegu_jni.so.elf"
done
"${GRADLE:-gradle}" -p sdk/android --build-cache --no-daemon --max-workers=1 -Pengine="$variant" assembleRelease assembleDebugAndroidTest
python3 platforms/android/verify_aar.py "$out/gradle/outputs/aar/negu-release.aar" "$bin"
sha256sum "$out"/gradle/outputs/aar/*release.aar "$out"/jni/*/*.so "$out"/symbols/*/*.dbg target/portable/fixtures/control.nbc > "$out/SHA256SUMS"
