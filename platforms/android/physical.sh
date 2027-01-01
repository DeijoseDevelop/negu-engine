#!/usr/bin/env bash
# Sólo un teléfono USB y el usuario principal. No cambiar ajustes ni vaciar logcat.
set -euo pipefail
cd "$(dirname "$0")/../.."
adb="${ANDROID_HOME:?}/platform-tools/adb"
serial=$("$adb" -d get-serialno)
device() { timeout 180 "$adb" -s "$serial" "$@"; }
[[ $(device shell am get-current-user) == 0 ]]
[[ $(device shell getprop ro.product.cpu.abi) == arm64-v8a ]]
api=$(device shell getprop ro.build.version.sdk)
[[ $api == 35 || $api == 36 ]]
out="$PWD/target/portable/android"
python3 platforms/android/splits.py --check
label="usb-api$api-$(device shell getconf PAGE_SIZE)"
package=dev.negu.consumer
existing=$(device shell pm list packages -u dev.negu)
[[ -z $existing ]] || { echo 'Ya existen paquetes Negu. Se conserva su estado.' >&2; exit 1; }
owned=
remove_test() {
    if [[ -n $owned ]]; then
        device uninstall "$owned" || return 1
        owned=
    fi
}
trap remove_test EXIT
source platforms/android/lifecycle.sh
battery() { device shell dumpsys battery | grep -E 'USB powered|^  (level|temperature):'; }
{
    device shell getprop ro.product.model
    device shell getprop ro.build.version.release
    device shell getprop ro.product.cpu.abi
    device shell getconf PAGE_SIZE
    battery
} | tee "$out/device-$label.txt"
launch() {
    local log="$dir/$label-$1.txt" pid
    device shell am start -W -S -n "$package/.MainActivity"
    pid=$(device shell pidof "$package")
    [[ $pid =~ ^[0-9]+$ ]]
    for ((i=0; i<25; i++)); do
        device logcat -d --pid="$pid" -v raw -s NeguPortable:I > "$log"
        if grep -Fxq "OK $variant 100/100 42" "$log"; then break; fi
        sleep 1
    done
    cat "$log"
    grep -Fxq "OK $variant 100/100 42" "$log"
    grep -Eq "^READY .* previous=$2$" "$log"
    device shell dumpsys meminfo "$package" > "$log.memory"
}
probe_windows() {
    local victim pid log
    for victim in 1 2; do
        log="$dir/windows-$label-$victim.txt"
        device shell am force-stop "$package"
        start_windows "$victim"
        pid=$(device shell pidof "$package")
        [[ $pid =~ ^[0-9]+$ ]]
        for ((i=0; i<12; i++)); do
            device logcat -d --pid="$pid" -v raw -s NeguPortable:I > "$log"
            if grep -Fxq "SURVIVED $((3-victim)) CLOSED $victim" "$log"; then break; fi
            sleep 1
        done
        cat "$log"
        if ! grep -Eq '^VISIBLE [0-9]+ [0-9]+$' "$log" ||
           ! grep -Fxq "SURVIVED $((3-victim)) CLOSED $victim" "$log"; then
            echo "Multiventana sin validar en $variant, cierre $victim" >&2
            windows_failed=1
        fi
    done
}
measure_apks() {
    local paths path
    paths=$(device shell pm path "$1")
    [[ -n $paths ]]
    while read -r path; do
        [[ $path == package:/data/app/*/*.apk ]]
        device shell -n stat -c '%s,%b,%B' "${path#package:}"
    done <<< "$paths" > "$2"
}
windows_failed=0
if [[ ${1:-} == --empty-control ]]; then
    device install --user 0 "$out/splits/empty/arm64-v8a/$api/"*.apk
    owned=dev.negu.empty
    measure_apks "$owned" "$out/empty-$label.blocks"
    remove_test
fi
for variant in runtime compiler; do
    dir="$out/$variant/consumer"
    apk="$out/$variant/gradle/outputs/apk/androidTest/debug/negu-debug-androidTest.apk"
    result="$out/$variant/instrumentation-$label.txt"
    sha256sum "$apk" "$dir/app.apk" >> "$out/device-$label.txt"
    device install --user 0 -t "$apk"
    owned=dev.negu.test
    device shell am instrument -w -e neguStress 1 dev.negu.test/androidx.test.runner.AndroidJUnitRunner | tee "$result"
    remove_test
    grep -Fxq 'OK (17 tests)' "$result"
    sed -n 's/^PM2,//p' "$result" > "$result.csv"
    awk -F, 'NR>1 && (NF!=6 || $1!=NR-2 || $2!=0 || $3!=0) {bad=1} END {exit bad || NR!=12}' "$result.csv"
    device install --user 0 "$dir/app.apk"
    owned=$package
    launch universal 0
    device shell am send-trim-memory "$package" RUNNING_LOW
    sleep 1
    device logcat -d --pid="$(device shell pidof "$package")" -v raw -s NeguPortable:I > "$dir/$label-trim.txt"
    grep -Fx COLLECTED "$dir/$label-trim.txt"
    device shell am force-stop "$package"
    parts=("$out/splits/$variant/arm64-v8a/$api/"*.apk)
    record="$dir/splits-$label.txt"
    sha256sum "${parts[@]}" > "$record"
    device install-multiple --user 0 -r "${parts[@]}"
    verify_installed_splits
    launch update 42
    remove_test
    device install-multiple --user 0 "${parts[@]}"
    owned=$package
    verify_installed_splits
    launch clean 0
    measure_apks "$package" "$record.blocks"
    [[ $(wc -l < "$record.blocks") == 2 ]]
    probe_windows
    remove_test
    battery | tee -a "$out/device-$label.txt"
done
exit "$windows_failed"
