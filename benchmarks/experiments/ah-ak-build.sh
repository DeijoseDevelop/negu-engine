#!/usr/bin/env bash
# Una compilación por vez, mismas combinaciones de features que AG.
set -euxo pipefail
out=$1
mkdir "$out"
cargo build --locked --release -p negu-cli
cp target/release/negu "$out/negu"
cargo build --locked --release -p negu-engine --features compiler,nano --example phase_bench --example multi_instance --example persistent_bench --example vm_work_profile --example compile_profile
cp target/release/examples/{phase_bench,multi_instance,persistent_bench,vm_work_profile,compile_profile} "$out/"
cargo build --locked --release -p negu-engine --no-default-features --features nano --example nano
cp target/release/examples/nano "$out/nano"
cargo build --locked --release -p negu-cli --features full --target-dir target/lab-full
cp target/lab-full/release/negu "$out/negu-full"
cargo build --locked --release -p negu-engine --features full,nano --example phase_bench --example multi_instance --example persistent_bench --example vm_work_profile --target-dir target/lab-full
for probe in phase_bench multi_instance persistent_bench vm_work_profile; do
    cp "target/lab-full/release/examples/$probe" "$out/$probe-full"
done
