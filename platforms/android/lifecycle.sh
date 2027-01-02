# El AVD pertenece a esta prueba. Cada paso exige una señal nueva de la actividad.
wait_log() {
    local expected=$1 log=$2
    for ((attempt=0; attempt<45; attempt++)); do
        device logcat -d -v raw -s NeguPortable:I AndroidRuntime:E > "$log"
        if grep -Fqx "$expected" "$log"; then return; fi
        if grep -Eq 'Process: dev\.negu\.consumer,|Fallo del consumidor' "$log"; then break; fi
        sleep 1
    done
    tail -20 "$log" >&2
    echo "Falta $expected" >&2
    return 1
}

background_activity() {
    # El Launcher de la imagen Google APIs de 4 KiB puede fallar en SystemUiProxy.
    if [[ $label == 16384 ]]; then
        device shell am start -W -a android.intent.action.MAIN -c android.intent.category.HOME >/dev/null
    else
        device shell am start -W -a android.settings.SETTINGS >/dev/null
    fi
}

exercise_activity() {
    local record=$1 log="$1.log" package=dev.negu.consumer
    local component="$package/.MainActivity"
    : > "$record"
    device logcat -c
    device shell am send-trim-memory "$package" RUNNING_LOW
    wait_log COLLECTED "$log"
    cat "$log" >> "$record"
    device logcat -c
    device shell cmd window user-rotation lock 1
    wait_log "READY landscape previous=42" "$log"
    grep -Fxq CLOSED "$log"
    cat "$log" >> "$record"
    device logcat -c
    # El lanzador puede forzar orientación vertical. Separar rotación y pausa.
    device shell cmd window user-rotation lock 0
    wait_log "READY portrait previous=42" "$log"
    grep -Fxq CLOSED "$log"
    cat "$log" >> "$record"
    device logcat -c
    background_activity
    wait_log CLOSED "$log"
    cat "$log" >> "$record"
    device logcat -c
    device shell am start -W -n "$component" >/dev/null
    wait_log "READY portrait previous=42" "$log"
    cat "$log" >> "$record"
    local old
    old=$(device shell pidof "$package")
    device logcat -c
    background_activity
    wait_log CLOSED "$log"
    cat "$log" >> "$record"
    device shell am kill "$package"
    for ((attempt=0; attempt<15; attempt++)); do
        if ! device shell pidof "$package" >/dev/null; then break; fi
        sleep 1
    done
    if device shell pidof "$package" >/dev/null; then
        echo "am kill no retiró el proceso. Se usa am force-stop." | tee -a "$record"
        device shell am force-stop "$package"
        if device shell pidof "$package" >/dev/null; then return 1; fi
    fi
    device logcat -c
    device shell am start -W -n "$component" >/dev/null
    wait_log "READY portrait previous=42" "$log"
    local current
    current=$(device shell pidof "$package")
    echo "PID $old -> $current" | tee -a "$record"
    [[ -n $old && -n $current && $current != "$old" ]]
    cat "$log" >> "$record"
    echo "Ciclo de vida correcto"
}

start_windows() {
    local victim=$1 slot
    for slot in 1 2; do
        device shell am start -W --windowingMode 5 -f 0x18080000 \
            -n dev.negu.consumer/.WindowProbe -d "negu://probe/$slot" \
            --ei slot "$slot" --ei close "$victim"
    done
}

# Exclusivo de un AVD temporal. Las dos tareas deben coincidir en el proceso.
exercise_windows() {
    local victim record
    for victim in 1 2; do
        record="$dir/windows-$label-$victim.txt"
        device shell am force-stop dev.negu.consumer
        device logcat -c
        start_windows "$victim"
        wait_log "SURVIVED $((3-victim)) CLOSED $victim" "$record"
        grep -Eq '^VISIBLE [0-9]+ [0-9]+$' "$record"
        device logcat -b crash -d >> "$record"
        if grep -Eq 'JNI DETECTED ERROR|Fatal signal|FATAL EXCEPTION' "$record"; then return 1; fi
    done
}

verify_installed_splits() {
    local paths path hash
    paths=$(device shell pm path "$package" | tr -d '\r')
    printf '%s\n' "$paths" >> "$record"
    [[ $(grep -c '^package:' <<< "$paths") == 2 ]]
    while IFS= read -r path; do
        [[ $path == package:/data/app/*/*.apk ]]
        if [[ $api == 24 ]]; then
            hash=$(device exec-out cat "${path#package:}" | sha256sum | cut -d' ' -f1)
        else
            hash=$(device shell -n sha256sum "${path#package:}" | cut -d' ' -f1)
        fi
        printf '%s\n' "$hash"
    done <<< "$paths" | sort > "$record.installed"
    sha256sum "${parts[@]}" | cut -d' ' -f1 | sort | diff -u "$record.installed" -
}

install_parts() {
    if [[ $api != 24 ]]; then
        device install-multiple "$@" "${parts[@]}"
        return
    fi
    # En API 24 ADB no devuelve el resultado de install-multiple.
    local session part name
    session=$(device shell pm install-create "$@")
    [[ $session =~ ^Success.*\[([0-9]+)\] ]] || { echo "$session" >&2; return 1; }
    session=${BASH_REMATCH[1]}
    for part in "${parts[@]}"; do
        name=${part##*/}
        device push "$part" "/data/local/tmp/$name"
        device shell pm install-write "$session" "$name" "/data/local/tmp/$name" | tee -a "$record" | grep '^Success'
    done
    device shell pm install-commit "$session" | tee -a "$record" | grep '^Success'
}

exercise_splits() {
    local record="$dir/splits-$label.txt" package=dev.negu.consumer
    local parts=("$out/splits/$variant/x86_64/$api/"*.apk)
    [[ ${#parts[@]} == 2 ]]
    sha256sum "$dir/app.aab" "${parts[@]}" > "$record"
    device shell am force-stop "$package"
    install_parts -r
    verify_installed_splits
    device logcat -c
    device shell am start -W -n "$package/.MainActivity"
    wait_log "OK $variant 100/100 42" "$record.log"
    grep -Eq '^READY .* previous=42$' "$record.log"
    cat "$record.log" >> "$record"
    device shell dumpsys meminfo "$package" >> "$record"
    device shell am force-stop "$package"
    device uninstall "$package"
    install_parts
    verify_installed_splits
    device shell pm clear "$package"
    device logcat -c
    device shell am start -W -n "$package/.MainActivity"
    wait_log "OK $variant 100/100 42" "$record.log"
    grep -Eq '^READY .* previous=0$' "$record.log"
    cat "$record.log" >> "$record"
    device shell am force-stop "$package"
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
