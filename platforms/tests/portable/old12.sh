#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
out="$PWD/target/portable/legacy12"
mkdir -p "$out"
src=$(mktemp -d)
trap 'rm -rf "$src"' EXIT
git archive 2553085 Cargo.toml Cargo.lock crates benchmarks/lab conformance/test262-runner | tar -x -C "$src"
cd "$src"
cargo build --release --locked -p negu-ffi --no-default-features --target-dir "$out"
