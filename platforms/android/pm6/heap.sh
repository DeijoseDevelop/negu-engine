#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
source platforms/android/pm6/device.sh
dir=$(mktemp -d "$out/heap-XXXXXXXX")
record_device
for variant in runtime compiler; do
    install_test dev.negu.test "$out/$variant/pm6/gradle/outputs/apk/androidTest/debug/negu-debug-androidTest.apk"
    sha256sum "$out/$variant/jni/arm64-v8a/"*.so >> "$dir/manifest"
    environment
    device shell -T perfetto --txt -c - -o - < platforms/android/pm6/heap.pbtxt > "$dir/$variant.trace" 2>"$dir/$variant.perfetto" &
    trace=$!
    sleep 2
    kill -0 "$trace" || { cat "$dir/$variant.perfetto"; exit 1; }
    for test in diagnostics.Pilot#memory SessionTest; do
        file="$dir/$variant-$test.log"
        device shell am instrument -w -e class "dev.negu.$test" dev.negu.test/androidx.test.runner.AndroidJUnitRunner > "$file"
        tail -6 "$file"
        grep -Eq '^OK \((1 test|15 tests)\)' "$file"
    done
    wait "$trace"
    environment
    cleanup
done
