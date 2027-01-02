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
    storage) prefix="pm6-" ;;
    lite) prefix="pm2-" ;;
    *) echo "Modo no válido" >&2; exit 2 ;;
esac
api=${3:-35}
label=$1
if [[ $api != 35 ]]; then
    [[ ( $api == 36 || $api == 24 && $mode == lite ) && $1 == 4096 ]] || exit 2
    label="api$api-$1"
fi
ram=2560
extra=()
gpu=swiftshader_indirect
if [[ $mode == lite || $mode == storage ]]; then
    python3 platforms/android/splits.py --check
    ram=1536
    if [[ $api == 24 ]]; then ram=1024; fi
    if [[ $1 == 16384 ]]; then ram=1792; fi
    ram=${NEGU_AVD_RAM:-$ram}
    [[ $ram == 1024 || $ram == 1536 || $ram == 1792 || $ram == 2048 ]] || exit 2
    label="$mode-$ram-api$api-$1"
    # Emulator 37.1.11 eleva -memory a 2560 MiB antes de invocar QEMU.
    gpu=host
    extra=(-feature -Vulkan -qemu -m "$ram")
fi
sdk=${ANDROID_HOME:?}
[[ -r /dev/kvm && -w /dev/kvm ]] || { echo 'KVM no disponible' >&2; exit 1; }
[[ -d "$sdk/system-images/android-$api/$tag/x86_64" ]] || { echo "Falta imagen API $api $tag" >&2; exit 1; }
adb="$sdk/platform-tools/adb"
export PATH="$sdk/platform-tools:$PATH"
out="$PWD/target/portable/android"
port=5584
if [[ $1 == 4096 ]]; then port=5586; fi
if [[ $api == 36 ]]; then port=5588; fi
serial="emulator-$port"
devices=$("$adb" devices)
if echo "$devices" | grep -q "^$serial[[:space:]]"; then exit 1; fi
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
    -no-snapshot -cores 1 -memory "$ram" -gpu "$gpu" -accel on "${extra[@]}" \
    > "$out/${prefix}emulator-$label.log" 2>&1 &
pid=$!
device() { timeout 180 "$adb" -s "$serial" "$@"; }
page_size() {
    if [[ $api == 24 ]]; then
        # La imagen Google APIs 24 carece de getconf.
        device shell cat /proc/self/smaps | awk '/^KernelPageSize:/ && !seen++ {print $2*1024}'
    else
        device shell getconf PAGE_SIZE
    fi
}
wait_boot() {
    for ((i=0; i<150; i++)); do
        kill -0 "$pid" || exit 1
        if [[ $(timeout 8 "$adb" -s "$serial" shell getprop sys.boot_completed 2>/dev/null || true) == 1 ]]; then break; fi
        sleep 3
    done
    [[ $(device shell getprop sys.boot_completed) == 1 ]]
    [[ $(device emu avd name | head -1 | tr -d '\r') == negu ]]
    [[ $(device shell getprop ro.product.cpu.abi) == x86_64 ]]
    [[ $(device shell getprop ro.build.version.sdk) == "$api" ]]
    [[ $(page_size) == "$1" ]]
}
wait_boot "$1"
if [[ $mode == storage ]]; then
    source platforms/android/lifecycle.sh
    dir=$(mktemp -d "$out/$label-XXXXXXXX")
    echo "$dir"
    device shell getprop ro.build.fingerprint > "$dir/device"
    for variant in empty runtime compiler; do
        parts=("$out/splits/$variant/x86_64/$api/"*.apk)
        package=dev.negu.consumer
        record="$dir/$variant.txt"
        sha256sum "${parts[@]}" > "$record"
        if [[ $variant == empty ]]; then
            package=dev.negu.empty
            device install "${parts[0]}"
            path=$(device shell pm path "$package")
            installed=$(device exec-out cat "${path#package:}" | sha256sum)
            [[ $installed == "$(sha256sum < "${parts[0]}")" ]]
        else
            device install-multiple "${parts[@]}"
            verify_installed_splits
        fi
        paths=$(device shell pm path "$package")
        while read -r path; do
            file="$dir/$variant-${path##*/}"
            device pull "${path#package:}" "$file" </dev/null >&2
            sha256sum "$file" | cut -d' ' -f1
        done <<< "$paths" | sort > "$record.pulled"
        sha256sum "${parts[@]}" | cut -d' ' -f1 | sort | diff -u "$record.pulled" -
        device shell sync
        measure_apks "$package" "$record.blocks"
        [[ $(wc -l < "$record.blocks") == ${#parts[@]} ]]
        cat "$record.blocks"
        device uninstall "$package"
    done
    exit 0
fi
if [[ $mode == lite && $api != 24 ]]; then
    # WindowManager lee la configuración de ventanas libres al arrancar.
    device shell settings put global enable_freeform_support 1
    device shell settings put global force_resizable_activities 1
    # SettingsProvider persiste los cambios de forma asíncrona.
    sleep 5
    device shell sync
    device reboot
    device wait-for-device
    wait_boot "$1"
    [[ $(device shell settings get global enable_freeform_support) == 1 ]]
    [[ $(device shell settings get global force_resizable_activities) == 1 ]]
    # Dar margen al aprovisionamiento antes de iniciar la instrumentación.
    sleep 15
fi
device shell setprop debug.checkjni 1
[[ $(device shell getprop debug.checkjni) == 1 ]]
{
    device shell getprop ro.build.fingerprint
    device shell getprop ro.product.cpu.abi
    page_size
    device shell getprop debug.checkjni
} | tee "$out/${prefix}device-$label.txt"
source platforms/android/lifecycle.sh
if [[ $mode == lite ]]; then
    device shell cat /proc/meminfo > "$out/memory-$label.txt"
    total=$(awk '/^MemTotal:/ {print $2}' "$out/memory-$label.txt")
    (( total > (ram-256)*1024 && total <= ram*1024 )) ||
        { echo "MemTotal inesperado ($total KiB para $ram MiB)" >&2; exit 1; }
fi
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
        if ! grep -Eq '^OK \((1[2-9]|[2-9][0-9]|[1-9][0-9]{2,}) tests\)' "$result"; then
            device logcat -b all -d > "$result.log"
            if (( api >= 30 )); then
                device shell dumpsys activity exit-info dev.negu.test > "$result.exit"
            fi
            exit 1
        fi
    fi
    if [[ $mode != instrumentation ]]; then
        dir="$out/$variant/consumer"
        apk="$dir/app.apk"
        "$sdk/build-tools/36.0.0/zipalign" -c -P 16 4 "$apk"
        sha256sum "$apk" >> "$out/${prefix}device-$label.txt"
        if (( api >= 35 )); then device shell cmd window user-rotation lock 0; fi
        device install -r "$apk"
        device shell pm clear dev.negu.consumer
        device logcat -c
        device shell am start -W -S -n dev.negu.consumer/.MainActivity
        result="$dir/result-$label.txt"
        wait_log "OK $variant 100/100 42" "$result"
        grep -Fx "OK $variant 100/100 42" "$result"
        if (( api >= 35 )); then exercise_activity "$dir/lifecycle-$label.txt"; fi
        if [[ $mode == lite ]]; then
            grep -Eq '^OK \((1[7-9]|[2-9][0-9]|[1-9][0-9]{2,}) tests\)' "$out/$variant/instrumentation-$label.txt"
            exercise_splits
            if (( api >= 35 )); then exercise_windows; fi
        fi
        device shell am force-stop dev.negu.consumer
    fi
done
