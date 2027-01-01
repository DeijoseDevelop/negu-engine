#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
export LC_ALL=C
test "$(uname -sm)" = "Linux x86_64"
base=platforms/tests/portable
root="$PWD/target/portable"
header=crates/negu-ffi/include/negu.h
"$base/prepare.sh"
"$base/old.sh"
"$base/old12.sh"
cc -std=c11 -Wall -Wextra -Werror -I"$(dirname "$header")" "$base/probe.c" -ldl -o "$root/probe"
"$root/probe" "$root/legacy/release/libnegu.so" legacy
"$root/probe" "$root/legacy12/release/libnegu.so" legacy12
cargo test --locked -p negu-engine --features nano --test installed_program d3_dynamic_nano_install_invoke_10000_and_modern_rejection -- --exact
for variant in runtime compiler; do
    args=()
    if [[ $variant == runtime ]]; then args=(--no-default-features); fi
    out="$root/desktop/$variant"
    mkdir -p "$out"
    lib="$out/release/libnegu.so"
    "$base/desktop.sh" "$variant"
    "$root/probe" "$lib" current
    cargo tree --locked -p negu-ffi "${args[@]}" -e normal,build,features -f '{p} {f}' > "$out/features.txt"
    if grep -Eq 'jit-hooks|aot-hooks|negu-(jit|aot)' "$out/features.txt"; then exit 1; fi
    if [[ $variant == runtime ]]; then
        if grep -q negu-compiler "$out/features.txt"; then exit 1; fi
    else
        grep -q negu-compiler "$out/features.txt"
        for name in c_abi legacy_abi_client legacy_abi_1_2_client; do
            cc -std=c11 -pthread -I"$(dirname "$header")" "crates/negu-ffi/tests/$name.c" "$lib" -lm -o "$out/$name"
            "$out/$name"
        done
    fi
    nm -D --defined-only "$lib" | awk '{print $3}' | sort > "$out/symbols.txt"
    sed -nE 's/^NEGU_API .*[^a-zA-Z_](negu_[a-z0-9_]+)\(.*/\1/p' "$header" | sort | diff -u - "$out/symbols.txt"
    {
        git rev-parse HEAD
        git status --short
        uname -a
        cat /etc/os-release
        rustc -Vv
        cargo -V
        cc --version
        c++ --version
        ld --version
        cmake --version
        getconf GNU_LIBC_VERSION
        echo "Core $variant release RUSTFLAGS=${RUSTFLAGS:-}"
        rustc --print cfg -C opt-level=3 | grep '^panic="unwind"'
        readelf -d "$lib" | grep NEEDED
        readelf -V "$lib" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu
        sha256sum "$lib" "$out/release/libnegu.a" "$header" "$base"/* "$out"/{symbols,features}.txt "$root/host/release/negu" "$root/legacy/release/libnegu.so"
    } > "$out/inventory.txt"
    cargo test --locked --release -p negu-ffi --test ffi_integration --target-dir "$out" "${args[@]}"
done
