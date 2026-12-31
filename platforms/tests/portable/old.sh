#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
out="$PWD/target/portable/legacy"
mkdir -p "$out"
src=$(mktemp -d)
trap 'rm -rf "$src"' EXIT
git archive 29c668e82c7d847160fcac9f54176937d4fabac8 Cargo.toml Cargo.lock crates benchmarks/lab conformance/test262-runner | tar -x -C "$src"
cd "$src"
cargo build --release --locked -p negu-ffi --target-dir "$out"
