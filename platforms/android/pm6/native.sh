#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
source platforms/android/pm6/device.sh
dir=$(mktemp -d "$out/native-XXXXXXXX")
record_device
bin="$ANDROID_HOME/ndk/28.2.13676358/toolchains/llvm/prebuilt/linux-x86_64/bin"
cc=$bin/aarch64-linux-android24-clang
src=platforms/tests/portable
(cd target/portable/fixtures && sha256sum -c ../../../platforms/tests/portable/SHA256SUMS)
flags=(-Wall -Wextra -Werror -O2 -Icrates/negu-ffi/include)
"$cc" -std=c11 "${flags[@]}" -Dmain=contract_main -c "$src/contract.c" -o "$dir/contract.o"
remote=$(device shell mktemp -d /data/local/tmp/negu.XXXXXXXX)
[[ $remote =~ ^/data/local/tmp/negu\.[a-zA-Z0-9]{8}$ ]]
trap 'device shell rm -r "$remote"' EXIT
for variant in runtime compiler; do
    stage="$dir/$variant"
    mkdir "$stage"
    cp target/portable/fixtures/*.nbc "$stage/"
    grep -F "  $out/$variant/consumer/app.apk" platforms/android/pm2/SHA256SUMS | sha256sum -c -
    unzip -p "$out/$variant/consumer/app.apk" lib/arm64-v8a/libnegu.so > "$stage/libnegu.so"
    link=(-L"$stage" -lnegu)
    "$cc" -std=c11 "${flags[@]}" platforms/android/pm6/stack.c "$dir/contract.o" "${link[@]}" -o "$stage/contract"
    "$cc" -std=c11 "${flags[@]}" "$src/interop.c" "${link[@]}" -o "$stage/interop"
    "$cc" -std=c11 "${flags[@]}" -DNEGU_CONTROL_MAIN "$src/control.c" "${link[@]}" -o "$stage/control"
    "$cc++" -std=c++17 -static-libstdc++ "${flags[@]}" -Isdk/cpp/include "$src/cpp_interop.cpp" "${link[@]}" -o "$stage/cpp_interop"
    (cd "$stage" && sha256sum ./* > SHA256SUMS)
    device push "$stage" "$remote/"
    device shell "cd $remote/$variant && sha256sum -c SHA256SUMS && export LD_LIBRARY_PATH=. &&
        ./contract $variant && ./interop . && ./control control.nbc $variant && ./cpp_interop . && echo PASS" | tee "$dir/$variant.log"
    grep -Fxq PASS "$dir/$variant.log"
done
