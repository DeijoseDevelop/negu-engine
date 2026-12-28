#!/usr/bin/env bash
# Desde la raíz, bajo scripts/limit-load.sh. Solo el piloto Linux x86-64.
set -euo pipefail
[[ $(uname -sm) == "Linux x86_64" ]]
bash scripts/check-native.sh x86_64-unknown-linux-gnu
manifest=backends/negu-jit/Cargo.toml
cargo test --locked --manifest-path "$manifest" --workspace
cargo test --locked --manifest-path "$manifest" --example promotion --example cost
cargo build --locked --release --manifest-path backends/negu-aot/Cargo.toml
cargo test --locked --manifest-path "$manifest" --test transition -- --include-ignored
cargo build --locked --release -p negu-cli -p negu-ffi
cargo build --locked --release --manifest-path "$manifest" --example performance
out=$(mktemp -d)
echo "Paquete experimental en $out"
NEGU_PERFORMANCE_PROBE=backends/negu-jit/target/release/examples/performance \
  platforms/dist/package.sh target/release "$out"
platforms/dist/verify-package.sh "$out"/negu-performance-experimental-*.tar.gz crates/negu-ffi/tests/legacy_abi_client.c
