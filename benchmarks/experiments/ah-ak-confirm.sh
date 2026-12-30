#!/usr/bin/env bash
# Mismo compilador y lotes completos en cada contraste. Ejecutar bajo limit-load.sh.
set -euo pipefail
root=$(realpath "$1")
a=$2 b=$3
lab=benchmarks/results/ah-ak/base/negu-lab
for session in s1 s2; do
    case $session in
        s1) seed=0x414b0401 ;;
        s2) seed=0x414b0402 ;;
    esac
    "$lab" paired --base "bin:$root/$a/nano:nano" --cand "bin:$root/$b/nano:nano" \
        --suite base --mode bytecode --pairs 30 --startup-pairs 100 --warmup 1 \
        --bootstrap 10000 --seed "$seed" --negu-compiler "$root/base/negu" \
        --out-name "isolate-$a-$b-$session" --workload arithmetic-loop \
        --workload richards --workload deltablue
done
