#!/usr/bin/env bash
# Inventario del ejecutor. Un host cruzado o traducido no acredita ejecución nativa.
set -euo pipefail
target=${1:?falta target Rust}
case "$target" in
  x86_64-*) arch=X64 ;;
  aarch64-*) arch=ARM64 ;;
  *) exit 1 ;;
esac
rustc -Vv
cargo -V
git rev-parse HEAD
uname -a
[[ $(rustc -Vv | tr -d '\r' | awk '/^host:/ {print $2}') == "$target" ]]
[[ ${RUNNER_ARCH:-$arch} == "$arch" ]]
case "$target" in
  *-apple-darwin)
    sw_vers
    [[ $(sysctl -in sysctl.proc_translated) != 1 ]]
    ;;
  *-linux-gnu)
    [[ $(uname -m) == "${target%%-*}" ]]
    cat /etc/os-release
    ;;
  *-windows-msvc)
    EXPECTED_ARCH="$arch" pwsh -NoProfile -Command '
      $r = [System.Runtime.InteropServices.RuntimeInformation]
      $r::OSDescription
      if ($r::OSArchitecture -ne $r::ProcessArchitecture -or $r::ProcessArchitecture.ToString() -ne $env:EXPECTED_ARCH) {exit 1}
    '
    ;;
  *) exit 1 ;;
esac
for profile in nano core full; do
  tree=$(cargo tree --locked -p negu-engine --no-default-features --features "$profile" --target "$target" -e normal,build,features)
  echo "$tree"
  if grep -Eq 'negu-jit|jit-hooks|cranelift|negu-aot' <<<"$tree"; then
    echo "Backend inesperado en $profile" >&2
    exit 1
  fi
done
