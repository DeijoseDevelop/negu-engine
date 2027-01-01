#!/usr/bin/env bash
# Sólo un AVD temporal. Nunca instalar sobre el teléfono ni un AVD del usuario.
set -euo pipefail
cd "$(dirname "$0")/../.."
case "${1:-}" in
    4096) tag=google_apis ;;
    16384) tag=google_apis_playstore_ps16k ;;
    *) echo "Uso: $0 4096|16384" >&2; exit 2 ;;
esac
mode=${2:-instrumentation}
case "$mode" in
    instrumentation) prefix="" ;;
    consumer) prefix="consumer-" ;;
    all) prefix="all-" ;;
    *) echo "Modo no válido" >&2; exit 2 ;;
esac
api=${3:-35}
label=$1
if [[ $api != 35 ]]; then
    [[ $api == 36 && $1 == 4096 ]] || exit 2
    label="api$api-$1"
fi
sdk=${ANDROID_HOME:?}
adb="$sdk/platform-tools/adb"
export PATH="$sdk/platform-tools:$PATH"
out="$PWD/target/portable/android"
port=5584
if [[ $1 == 4096 ]]; then port=5586; fi
if [[ $api == 36 ]]; then port=5588; fi
serial="emulator-$port"
if "$adb" devices | grep -q "^$serial[[:space:]]"; then exit 1; fi
pid=
tmp=$(mktemp -d "$out/avd.XXXXXXXX")
export ANDROID_AVD_HOME="$tmp"
cleanup() {
    if [[ -n ${pid:-} ]]; then
        kill "$pid" 2>/dev/null || true
        wait "$pid" || true
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
echo no | "$sdk/cmdline-tools/latest/bin/avdmanager" create avd --name negu \
    -k "system-images;android-$api;$tag;x86_64"
"$sdk/emulator/emulator" -avd negu -port "$port" -no-window -no-audio -no-boot-anim \
    -no-snapshot -cores 1 -memory 2560 -gpu swiftshader_indirect -accel on \
    > "$out/${prefix}emulator-$label.log" 2>&1 &
pid=$!
device() { timeout 180 "$adb" -s "$serial" "$@"; }
for ((i=0; i<150; i++)); do
    kill -0 "$pid" || exit 1
    if [[ $(device shell getprop sys.boot_completed 2>/dev/null || true) == 1 ]]; then break; fi
    sleep 3
done
[[ $(device shell getprop sys.boot_completed) == 1 ]]
[[ $(device emu avd name | head -1 | tr -d '\r') == negu ]]
[[ $(device shell getprop ro.product.cpu.abi) == x86_64 ]]
[[ $(device shell getprop ro.build.version.sdk) == "$api" ]]
[[ $(device shell getconf PAGE_SIZE) == "$1" ]]
device shell setprop debug.checkjni 1
[[ $(device shell getprop debug.checkjni) == 1 ]]
{
    device shell getprop ro.build.fingerprint
    device shell getprop ro.product.cpu.abi
    device shell getconf PAGE_SIZE
    device shell getprop debug.checkjni
} | tee "$out/${prefix}device-$label.txt"
source platforms/android/lifecycle.sh
for variant in runtime compiler; do
    if [[ $mode != consumer ]]; then
        apk="$out/$variant/gradle/outputs/apk/androidTest/debug/negu-debug-androidTest.apk"
        "$sdk/build-tools/36.0.0/zipalign" -c -P 16 4 "$apk"
        sha256sum "$apk" >> "$out/${prefix}device-$label.txt"
        device install -r -t "$apk"
        device logcat -c
        result="$out/$variant/instrumentation-$label.txt"
        device shell am instrument -w dev.negu.test/androidx.test.runner.AndroidJUnitRunner | tee "$result"
        device logcat -b crash -d > "$out/$variant/crash-$label.txt"
        if grep -Eq 'JNI DETECTED ERROR|Fatal signal|Process: dev[.]negu[.]test' "$out/$variant/crash-$label.txt"; then exit 1; fi
        grep -Eq '^OK \((1[2-9]|[2-9][0-9]|[1-9][0-9]{2,}) tests\)' "$result"
    fi
    if [[ $mode != instrumentation ]]; then
        dir="$out/$variant/consumer"
        apk="$dir/app.apk"
        "$sdk/build-tools/36.0.0/zipalign" -c -P 16 4 "$apk"
        sha256sum "$apk" >> "$out/${prefix}device-$label.txt"
        device shell cmd window user-rotation lock 0
        device install -r "$apk"
        device shell pm clear dev.negu.consumer
        device logcat -c
        device shell am start -W -S -n dev.negu.consumer/.MainActivity
        result="$dir/result-$label.txt"
        wait_log "OK $variant 100/100 42" "$result"
        grep -Fx "OK $variant 100/100 42" "$result"
        exercise_activity "$dir/lifecycle-$label.txt"
        device shell am force-stop dev.negu.consumer
    fi
done
