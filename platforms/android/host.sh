#!/usr/bin/env bash
# Control JNI de Linux. Los sustitutos de android.os nunca entran en el APK.
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="${JAVA_HOME:?}/bin:$PATH"
cache="${GRADLE_USER_HOME:-$HOME/.gradle}/caches/modules-2/files-2.1"
out="$PWD/target/portable/android/host"
mkdir -p "$out"
(cd target/portable/fixtures && sha256sum -c ../../../platforms/tests/portable/SHA256SUMS)
cp=""
for path in org.jetbrains.kotlin/kotlin-{stdlib,compiler-embeddable,reflect,script-runtime,daemon-embeddable}/2.2.21 \
    org.jetbrains.kotlinx/kotlinx-coroutines-core-jvm/1.10.2 org.jetbrains/annotations/23.0.0 \
    junit/junit/4.13.2 org.hamcrest/hamcrest/2.2; do
    jar=("$cache/$path"/*/"$(basename "${path%/*}")-${path##*/}.jar")
    [[ -f ${jar[0]} ]] || { echo "Falta $path" >&2; exit 1; }
    cp="${cp:+$cp:}${jar[0]}"
done
app=platforms/tests/android-app
flags=(-Wall -Wextra -Werror -fPIC -I"$JAVA_HOME/include" -I"$JAVA_HOME/include/linux" -Icrates/negu-ffi/include)
lib=target/portable/desktop/runtime/release
gcc -std=c11 -pthread -shared "${flags[@]}" platforms/android/{session,bridge}.c \
    platforms/tests/portable/control.c -L"$lib" -lnegu -o "$out/libnegu_jni.so"
gcc -std=c11 "${flags[@]}" -c "$app/src/main/cpp/consumer.c" -o "$out/consumer.o"
g++ -std=c++17 -shared "${flags[@]}" -Isdk/cpp/include "$app/src/main/cpp/consumer.cpp" \
    "$out/consumer.o" -L"$lib" -lnegu -o "$out/libnegu_consumer.so"
rustc --edition 2024 --crate-type=cdylib "$app/peer.rs" -o "$out/libnegu_peer.so"
java -XX:ActiveProcessorCount=1 -Xmx448m -cp "$cp" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler \
    -no-stdlib -no-reflect -classpath "$cp" -d "$out/test.jar" platforms/android/host/*.kt \
    sdk/android/src/{main,androidTest}/java/dev/negu/*.kt "$app/src/main/java/dev/negu/consumer/NativeConsumers.kt"
for v in runtime compiler; do
    lib="$PWD/target/portable/desktop/$v/release"
    sha256sum "$lib/libnegu.so" "$out"/*.so "$out/test.jar" > "$out/$v.sha256"
    runner=(timeout 120 java -Xcheck:jni -XX:ActiveProcessorCount=1 -Xmx256m
            -Dvariant="$v" -Djava.library.path="$out" -cp "$out/test.jar:$cp")
    LD_LIBRARY_PATH="$lib" "${runner[@]}" org.junit.runner.JUnitCore \
        dev.negu.SessionTest dev.negu.NeguTest dev.negu.Clients 2>&1 | tee "$out/$v.log"
    for mode in default int fixed; do
        case "$mode" in
            default) flags=() ;;
            int) flags=(-Xint) ;;
            fixed) flags=(-Xint -Xms32m -Xmx32m -XX:+AlwaysPreTouch) ;;
        esac
        csv="$out/$v-$mode.csv"
        LD_LIBRARY_PATH="$lib" "${runner[@]}" -XX:+UseSerialGC "${flags[@]}" dev.negu.ClientsKt | tee "$csv"
        [[ $(wc -l < "$csv") == 12 ]]
    done
    if grep -Eq 'WARNING in native method|JNI WARNING|FATAL ERROR' "$out/$v.log"; then exit 1; fi
done
