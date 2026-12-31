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
    device logcat -c
    device shell am start -W -n "$component" >/dev/null
    wait_log "READY portrait previous=42" "$log"
    local current
    current=$(device shell pidof "$package")
    [[ -n $old && -n $current && $current != "$old" ]]
    echo "PID $old -> $current" >> "$record"
    cat "$log" >> "$record"
    echo "Ciclo de vida correcto"
}
