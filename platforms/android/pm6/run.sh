#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
out=target/portable/android
adb="$ANDROID_HOME/platform-tools/adb"
serial=$("$adb" -d get-serialno)
device() { timeout 180 "$adb" -s "$serial" "$@"; }
[[ $(device shell am get-current-user) == 0 ]]
[[ $(device shell getprop ro.product.cpu.abi) == arm64-v8a ]]
existing=$(device shell pm list packages -u dev.negu)
[[ -z $existing ]] || { echo 'Hay paquetes de Negu instalados.' >&2; exit 1; }
dir=$(mktemp -d "$out/pilot-XXXXXXXX")
echo "$dir"
owned=0
cleanup() {
    if (( owned )); then
        device uninstall dev.negu.test || return 1
        owned=0
    fi
}
trap cleanup EXIT
{
    git rev-parse HEAD
    git diff sdk/android/build.gradle
    sha256sum platforms/android/pm6/{probe.c,java/Pilot.kt,build.sh,run.sh,report.py} target/portable/fixtures/{control,number}.nbc
    device shell 'getprop ro.product.model; getprop ro.soc.model; getprop ro.build.fingerprint; getprop ro.product.cpu.abi; getconf PAGE_SIZE; getprop debug.checkjni'
} > "$dir/manifest"
environment() {
    {
        date -u +%FT%TZ
        device shell dumpsys battery | grep -E 'USB powered|^  (level|temperature):'
        device shell dumpsys thermalservice | grep 'Thermal Status:'
        device shell dumpsys display | grep -oE 'renderFrameRate [0-9.]+' | sed -n '1p'
    } | tee -a "$dir/environment"
}
for variant in runtime compiler; do
    apk="$out/$variant/pm6/gradle/outputs/apk/androidTest/debug/negu-debug-androidTest.apk"
    sha256sum "$apk" "$out/$variant/jni/arm64-v8a/"*.so >> "$dir/manifest"
    "$ANDROID_HOME/build-tools/36.0.0/zipalign" -c -P 16 4 "$apk"
    reference="$out/$variant/gradle/outputs/apk/androidTest/debug/negu-debug-androidTest.apk"
    for member in lib/arm64-v8a/{libnegu,libnegu_jni}.so assets/{control,number}.nbc; do
        hash=$(unzip -p "$apk" "$member" | sha256sum)
        expected=$(unzip -p "$reference" "$member" | sha256sum)
        [[ $hash == "$expected" ]]
        echo "$variant $member $hash" >> "$dir/manifest"
    done
    device install --user 0 -t "$apk"
    owned=1
    installed=$(device shell pm path dev.negu.test)
    [[ $installed == package:/data/app/*/base.apk ]]
    actual=$(device exec-out cat "${installed#package:}" | sha256sum)
    [[ $actual == "$(sha256sum < "$apk")" ]]
    for sample in timings1 timings2 timings3 memory; do
        name="$variant-$sample"
        echo "$name" | tee -a "$dir/environment"
        environment
        device shell am instrument -w -e class "dev.negu.diagnostics.Pilot#${sample%[0-9]}" \
            dev.negu.test/androidx.test.runner.AndroidJUnitRunner > "$dir/$name.log"
        tail -6 "$dir/$name.log"
        grep -Fxq 'OK (1 test)' "$dir/$name.log"
        sed -n 's/^PM6,//p' "$dir/$name.log" > "$dir/$name.csv"
    done
    environment
    cleanup
done
python3 platforms/android/pm6/report.py "$dir"
