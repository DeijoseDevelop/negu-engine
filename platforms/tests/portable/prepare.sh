#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
out=target/portable
mkdir -p "$out/fixtures"
cargo build --locked --release -p negu-cli --target-dir "$out/host"
fixtures="$PWD/$out/fixtures"
for name in control number eval function modern exception interrupt session interop edges; do
    "$out/host/release/negu" build "platforms/tests/portable/$name.js" --target bytecode --strip-debug -o "$fixtures/$name.nbc"
done
NEGU_EXPORT_FIXTURES="$fixtures" cargo test --locked -p negu-bytecode --test verifier_fuzz \
    frozen_nbc_v10_v11_v12_fixtures_round_trip_and_reject_future_versions -- --exact
cd "$fixtures"
shasum -a 256 control.nbc number.nbc eval.nbc function.nbc modern.nbc exception.nbc interrupt.nbc \
    interop.nbc edges.nbc v1{0,1,2,3}.nbc v20.nbc corrupt.nbc session.nbc > SHA256SUMS
diff -u "$OLDPWD/platforms/tests/portable/SHA256SUMS" SHA256SUMS
