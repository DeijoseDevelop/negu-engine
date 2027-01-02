#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
source platforms/android/pm6/device.sh
source platforms/android/lifecycle.sh
api=$(device shell getprop ro.build.version.sdk)
[[ $api == 35 || $api == 36 ]]
python3 platforms/android/splits.py --check
NEGU_CONSUMER_REVISION=2 python3 platforms/android/splits.py --check
dir=$(mktemp -d "$out/rollback-XXXXXXXX")
record_device
package=dev.negu.consumer
for variant in runtime compiler; do
    for phase in original upgrade restored; do
        folder=$out
        expected=0
        version=1
        flags=()
        if [[ $phase == upgrade ]]; then
            folder="$out/revision2"
            expected=42
            version=2
            flags=(-r)
        fi
        record="$dir/$variant-$phase.txt"
        parts=("$folder/splits/$variant/arm64-v8a/$api/"*.apk)
        sha256sum "${parts[@]}" > "$record"
        device install-multiple --user 0 "${flags[@]}" "${parts[@]}"
        owned=$package
        verify_installed_splits
        device shell dumpsys package "$package" | grep -E "versionCode=$version " >> "$record"
        device shell am start -W -S -n "$package/.MainActivity" >> "$record"
        pid=$(device shell pidof "$package")
        [[ $pid =~ ^[0-9]+$ ]]
        for ((i=0; i<30; i++)); do
            events=$(device logcat -d --pid="$pid" -v raw -s NeguPortable:I)
            if grep -Fxq "OK $variant 100/100 42" <<< "$events"; then break; fi
            sleep 0.5
        done
        echo "$events" | tee -a "$record"
        grep -Eq "^READY .* previous=$expected$" "$record"
        grep -Fxq "OK $variant 100/100 42" "$record"
        if [[ $phase == upgrade ]]; then grep -Eq '^STORAGE app=[1-9]' "$record"; fi
        if [[ $phase != original ]]; then cleanup; fi
    done
    diff -u "$dir/$variant-original.txt.installed" "$dir/$variant-restored.txt.installed"
done
