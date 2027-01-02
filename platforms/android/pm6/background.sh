#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
source platforms/android/pm6/device.sh
dir=$(mktemp -d "$out/background-XXXXXXXX")
record_device
package=dev.negu.consumer
wait_event() {
    for ((i=0; i<30; i++)); do
        device logcat -d --pid="$pid" -v raw -s NeguPortable:I > "$log"
        if grep -Fxq "$1" "$log"; then return; fi
        sleep 0.5
    done
    cat "$log" >&2
    return 1
}
for variant in runtime compiler; do
    apk="$out/$variant/consumer/app.apk"
    grep -F "  $apk" platforms/android/pm2/SHA256SUMS | sha256sum -c -
    install_test "$package" "$apk"
    for previous in 0 42; do
        device shell am start -W -n "$package/.MainActivity"
        pid=$(device shell pidof "$package")
        [[ $pid =~ ^[0-9]+$ ]]
        log="$dir/$variant-$pid.log"
        wait_event "OK $variant 100/100 42"
        grep -E "^READY .* previous=$previous$" "$log"
        if (( previous == 42 )); then
            [[ $pid != "$old" ]]
            echo "$variant $old -> $pid" | tee -a "$dir/manifest"
            break
        fi
        old=$pid
        device shell am start -W -a android.intent.action.MAIN -c android.intent.category.HOME >/dev/null
        wait_event CLOSED
        device shell am kill "$package"
        for ((i=0; i<15; i++)); do
            if ! device shell pidof "$package" >/dev/null; then break; fi
            sleep 1
        done
        if device shell pidof "$package"; then exit 1; fi
    done
    cleanup
done
