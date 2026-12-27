#!/usr/bin/env bash
# Un solo grupo para toda la carga, incluidos los procesos hijos.
set -euo pipefail
if (($# == 0)); then echo "Uso: $0 programa [argumentos...]" >&2; exit 2; fi
export CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 RAYON_NUM_THREADS=1 MAKEFLAGS=-j1 NEGU_LAB_JOBS=1
exec 9>"${XDG_RUNTIME_DIR:?}/negu-load.lock"
flock -n 9 || { echo 'Ya hay una carga pesada en marcha.' >&2; exit 1; }
memory_available() {
    awk '/^MemTotal:/ {total=$2} /^MemAvailable:/ {avail=$2}
 END {exit !(total && avail >= 4194304 && avail >= total/5)}' /proc/meminfo
}
cpu_sample() {
    awk 'NR==1 {printf "%.0f %.0f\n", $4+$5+$6+$7+$8+$9+$2+$3, $5+$6; exit}' /proc/stat
}
monitor_load() {
    local total idle prev rest high=0
    read -r prev rest < <(cpu_sample)
    while sleep 3; do
        read -r total idle < <(cpu_sample)
        if (( (idle-rest)*100 < (total-prev)*15 )); then
            high=$((high+1))
        else
            high=0
        fi
        if ! memory_available || (( high >= 3 )); then
            echo 'Carga detenida por presión de CPU o RAM.' >&2
            systemctl --user stop negu-load.scope
            return
        fi
        prev=$total
        rest=$idle
    done
}
memory_available ||
    { echo 'Memoria disponible insuficiente.' >&2; exit 1; }
# Evita arrancar durante otra compilación. Dos ventanas con margen.
ready=0
read -r prev rest < <(cpu_sample)
while (( ready < 2 )); do
    sleep 3
    read -r total idle < <(cpu_sample)
    if memory_available && (( total > prev && (idle-rest)*100 >= (total-prev)*30 )); then
        ready=$((ready+1))
    else
        ready=0
    fi
    prev=$total
    rest=$idle
done
monitor_load &
monitor=$!
trap 'kill "$monitor" 2>/dev/null || true' EXIT
systemd-run --user --scope --unit=negu-load --collect \
    -p CPUQuota=75% -p MemoryHigh=2G -p MemoryMax=3G -p MemorySwapMax=0 \
    nice -n 15 "$@"
