#!/usr/bin/env bash
# Materializa una variante sin tocar el árbol de trabajo ni el índice de Git.
set -euo pipefail
out=$1
omit=${2:-none}
case "$omit" in
    none|ah2|ah4|ai3|aj2|ak2|ak3) ;;
    *) echo "Variante desconocida: $omit" >&2; exit 2 ;;
esac
mkdir "$out"
out=$(realpath "$out")
git archive 372d415f64d5ae5e1c4b006e3b66ea2d3372bc2b Cargo.toml Cargo.lock crates benchmarks/lab benchmarks/workloads conformance/test262-runner | tar -x -C "$out"
for patch in benchmarks/experiments/ah-ak/*.patch; do
    if [[ ${patch##*/} != "$omit.patch" ]]; then
        patch -s --fuzz=0 -d "$out" -p1 < "$patch"
    fi
done
cp crates/negu-engine/tests/{ah_ak,audit_au2}.rs "$out/crates/negu-engine/tests/"
