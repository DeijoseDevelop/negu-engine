#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
source platforms/android/pm6/device.sh
source platforms/android/pm6/power.sh
dir=$(mktemp -d "$out/release-XXXXXXXX")
record_device
package=dev.negu.consumer
for variant in runtime compiler; do
    apk="$out/$variant/consumer/app.apk"
    grep -F "  $apk" platforms/android/pm2/SHA256SUMS | sha256sum -c -
    install_test "$package" "$apk"
    environment
    echo "iteration,pid,total_ms,wait_ms" > "$dir/$variant.csv"
    previous=
    for ((i=0; i<=100; i++)); do
        log="$dir/$variant-$i.log"
        device shell am start -W -S -n "$package/.MainActivity" > "$log"
        grep -Fxq 'Status: ok' "$log"
        grep -Fxq 'LaunchState: COLD' "$log"
        pid=$(device shell pidof "$package")
        [[ $pid =~ ^[0-9]+$ && $pid != "$previous" ]]
        previous=$pid
        for ((attempt=0; attempt<20; attempt++)); do
            events=$(device logcat -d --pid="$pid" -v raw -s NeguPortable:I)
            if grep -Fxq "OK $variant 100/100 42" <<< "$events"; then break; fi
            sleep 0.25
        done
        echo "$events" >> "$log"
        grep -Fxq "OK $variant 100/100 42" "$log"
        expected=42
        if (( i == 0 )); then expected=0; fi
        grep -Eq "^READY .* previous=$expected$" "$log"
        total=$(awk '/^TotalTime:/ {print $2}' "$log")
        elapsed=$(awk '/^WaitTime:/ {print $2}' "$log")
        [[ $total =~ ^[0-9]+$ && $elapsed =~ ^[0-9]+$ ]]
        echo "$i,$pid,$total,$elapsed" >> "$dir/$variant.csv"
        if (( i % 25 == 0 )); then echo "$variant $i"; environment; fi
    done
    measure_power
    cleanup
done
