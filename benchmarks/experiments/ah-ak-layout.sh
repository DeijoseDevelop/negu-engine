#!/usr/bin/env bash
# Control de disposición en Linux x86-64 con lld. No se usa en distribución.
set -euo pipefail
out=$(realpath "$1")
root=$PWD
cd "$out/source"
for patch_file in "$root"/benchmarks/experiments/ah-ak/*.patch; do
    patch --fuzz=0 -s -p1 < "$patch_file"
done
for offset in 0 16 32 48; do
    dir=$out/align$offset
    mkdir "$dir"
    # El script conserva las secciones de entrada y su orden.
    printf 'SECTIONS { .negu_pad : { . += %s; } } INSERT BEFORE .text;\n' "$offset" > "$dir/layout.ld"
    cargo rustc --locked --release -p negu-engine --no-default-features --features nano \
        --example nano -- -C "link-arg=-Wl,-T,$dir/layout.ld"
    cp target/release/examples/nano "$dir"
    nm -SC "$dir/nano" | grep -E 'dispatch_until|push_call_from_regs_with_nt' > "$dir/symbols"
    readelf -SW "$dir/nano" > "$dir/sections"
    sha256sum "$dir/nano" >> "$out/hashes"
done
