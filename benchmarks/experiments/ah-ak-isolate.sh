#!/usr/bin/env bash
# Ejecutar desde la raíz con scripts/limit-load.sh. Un árbol y una ruta por campaña.
set -euo pipefail
out=$1
mkdir "$out"
out=$(realpath "$out")
root=$PWD
source_dir=$out/source
mkdir "$source_dir"
git archive 372d415f64d5ae5e1c4b006e3b66ea2d3372bc2b Cargo.toml Cargo.lock crates benchmarks/lab benchmarks/workloads conformance/test262-runner | tar -x -C "$source_dir"
rustc -Vv > "$out/environment"
uname -a >> "$out/environment"
lscpu >> "$out/environment"
systemctl --user show negu-load.scope -p MemoryMax -p MemoryHigh -p CPUQuotaPerSecUSec >> "$out/environment"
for id in base aj2 ai3 ah2 ah4 ak2 ak3 all; do
    echo "$id $(date -u)"
    mkdir "$out/$id"
    patches=()
    case $id in
        base) ;;
        all) patches=("$root"/benchmarks/experiments/ah-ak/*.patch) ;;
        *) patches=("$root/benchmarks/experiments/ah-ak/$id.patch") ;;
    esac
    for p in "${patches[@]}"; do patch --fuzz=0 -s -d "$source_dir" -p1 < "$p"; done
    (
        cd "$source_dir"
        cargo build --locked --release -p negu-engine --no-default-features --features nano --example nano
        cp target/release/examples/nano "$out/$id/"
        if [[ $id == base || $id == ak3 ]]; then
            cargo build --locked --release -p negu-engine --example compile_profile
            cp target/release/examples/compile_profile "$out/$id/"
            "$out/$id/compile_profile" > "$out/$id/compile.json"
            cargo build --locked --release -p negu-cli
            cp target/release/negu "$out/$id/"
        fi
    )
    sha256sum "$out/$id/nano" >> "$out/hashes"
    nm -SC "$out/$id/nano" | grep -E 'dispatch_until|push_call_from_regs_with_nt' > "$out/$id/symbols"
    for ((i=${#patches[@]}-1; i>=0; i--)); do
        patch -s -R --fuzz=0 -d "$source_dir" -p1 < "${patches[i]}"
    done
done
