# Serie separada, después de los arranques sin instrumentación.
measure_power() {
    device shell am force-stop dev.negu.consumer
    environment
    device shell -T perfetto --txt -c - -o - < platforms/android/pm6/power.pbtxt > "$dir/$variant.trace" 2>"$dir/$variant.perfetto" &
    trace=$!
    sleep 2
    kill -0 "$trace" || { cat "$dir/$variant.perfetto"; exit 1; }
    device shell cat /proc/uptime >> "$dir/$variant-power.log"
    sleep 10
    device shell cat /proc/uptime >> "$dir/$variant-power.log"
    for ((i=0; i<10; i++)); do
        device shell am start -W -S -n dev.negu.consumer/.MainActivity >> "$dir/$variant-power.log"
        pid=$(device shell pidof dev.negu.consumer)
        [[ $pid =~ ^[0-9]+$ ]]
        sleep 0.3
        device logcat -d --pid="$pid" -v raw -s NeguPortable:I | grep -Fx "OK $variant 100/100 42" >> "$dir/$variant-power.log"
    done
    device shell cat /proc/uptime >> "$dir/$variant-power.log"
    wait "$trace"
    environment
}
