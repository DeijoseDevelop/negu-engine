#!/usr/bin/env bash
# Desde la raíz, dentro de scripts/limit-load.sh.
set -euo pipefail
out=benchmarks/results/al-ao
mkdir -p "$out"
case ${1:?al|mix|am|an|ao} in
al)
    cargo run --locked --release -p negu-engine --features fixed-handles --example fixed_nano_sweep -- --minimum > "$out/fixed.json"
    cargo build --locked --release -p negu-engine --no-default-features --features nano --example minimal_host
    bin=target/release/examples/minimal_host
    bash benchmarks/experiments/check-nano-symbols.sh "$bin"
    nm -SC --size-sort "$bin" > "$out/nano.nm"
    readelf -Wr "$bin" > "$out/nano.reloc"
    size "$bin" > "$out/nano.size"
    cargo build --locked --profile release-size -p negu-engine --no-default-features --features nano --example minimal_host
    stat -c %s target/release-size/examples/minimal_host > "$out/nano.bytes"
    ;;
mix)
    cargo build --release --locked -p negu-engine --features nano --example vm_work_profile
    for profile in nano core; do
        tier=t1
        if [[ $profile == nano ]]; then tier=t0; fi
        for mode in on off; do
            flags=()
            if [[ $mode == off ]]; then flags+=(--no-counters); fi
            target/release/examples/vm_work_profile --profile "$profile" --tier "$tier" --runs 1 "${flags[@]}" > "$out/$profile-$mode.json"
        done
    done
    ;;
am)
    cargo build --locked --release -p negu-ffi
    cc -std=c11 -O2 -Wall -Wextra -Werror -Icrates/negu-ffi/include benchmarks/experiments/am-boundary.c -Ltarget/release -lnegu -o "$out/boundary"
    LD_LIBRARY_PATH=target/release "$out/boundary" > "$out/am-${2:?etiqueta}.csv"
    ;;
an)
    for profile in core full; do
        cargo run --locked --release -p negu-engine --features "$profile" --example full_tools_bench -- --t1 --images "$out/images" --json "$out/$profile.json"
    done
    ;;
ao)
    manifest=backends/negu-jit/Cargo.toml
    cargo test --locked --manifest-path "$manifest" --workspace --all-targets
    cargo run --locked --manifest-path "$manifest" --release --example ab2_coverage > "$out/methods.txt" 2> "$out/methods.log"
    ;;
*) exit 2 ;;
esac
