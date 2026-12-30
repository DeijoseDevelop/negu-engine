#!/usr/bin/env bash
# Un proceso independiente por sesión. La misma imagen se entrega a A y B.
set -euo pipefail
base=$(realpath "$1") cand=$(realpath "$2") session=$3
campaign=${4:-first}
case "$campaign/$session" in
    first/s1) seed=0x4e454755414b0101 ;;
    first/s2) seed=0x4e454755414b0201 ;;
    second/s1) seed=0x4e454755414b0102 ;;
    second/s2) seed=0x4e454755414b0202 ;;
    *) exit 2 ;;
esac
prefix=
if [[ $campaign == second ]]; then prefix=second-; fi
for profile in nano core full; do
    tier=t1 cli=negu
    case $profile in
        nano) tier=nano cli=nano ;;
        full) cli=negu-full ;;
    esac
    "$base/negu-lab" paired --base "bin:$base/$cli:$tier" --cand "bin:$cand/$cli:$tier" \
        --mode bytecode --suite base --pairs 30 --startup-pairs 100 --warmup 1 \
        --bootstrap 10000 --seed "$seed" --negu-compiler "$base/negu" \
        --out-name "${prefix}ah-ak-$session-$profile"
done
