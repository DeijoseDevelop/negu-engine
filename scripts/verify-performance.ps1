# El paso previo de CI valida el host nativo, las dependencias y los permisos.
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
$env:CARGO_BUILD_JOBS = "1"
$env:RUST_TEST_THREADS = "1"
$Manifest = "backends/negu-jit/Cargo.toml"
$Examples = "backends/negu-jit/target/release/examples"
$Evidence = New-Item -ItemType Directory -Force -Path "target/pilot-evidence"
$Root = Join-Path $env:RUNNER_TEMP ([System.Guid]::NewGuid().ToString("N"))
$Archive = Join-Path $Root "archive"
$Extract = Join-Path $Root "installed"

git rev-parse HEAD | Set-Content "$Evidence/revision.txt"
rustc -Vv | Set-Content "$Evidence/rustc.txt"
cargo test --locked --manifest-path $Manifest --workspace
cargo test --locked --manifest-path $Manifest --example cost --example promotion
cargo build --locked --release --manifest-path $Manifest --example performance --example promotion --example cost
cargo build --locked --release -p negu-cli -p negu-ffi
& "$Examples/promotion.exe" | Set-Content "$Evidence/sweep.csv"
./platforms/dist/package.ps1 -BuildDir target/release -OutDir $Archive -PerformanceProbe "$Examples/performance.exe"
$Zip = Get-ChildItem -Path $Archive -Filter "negu-performance-experimental-*.zip"
Expand-Archive -LiteralPath $Zip.FullName -DestinationPath $Extract
$Installed = Join-Path $Extract $Zip.BaseName
$Diagnostic = Join-Path $Installed "bin/negu-performance.exe"
$Caps = & $Diagnostic --capabilities
$Disabled = & $Diagnostic
$Enabled = & $Diagnostic --jit
@($Caps, $Disabled, $Enabled) | Tee-Object -FilePath "$Evidence/probe.txt"
$Backend = if ($env:RUNNER_ARCH -eq "ARM64") { "baseline-aarch64" } else { "baseline-x64" }
if ($Caps -notmatch "jit_default=false backend=$Backend ffi_jit=false" -or
    $Disabled -ne "result=42 native_entries=0 deopts=0 reason=disabled" -or
    $Enabled -ne "result=42 native_entries=1 deopts=0 reason=none") {
  throw "El diagnóstico instalado no verificó ambas rutas"
}
foreach ($Client in "c_abi","legacy_abi_client") {
  $Binary = Join-Path $Installed "lib/$Client.exe"
  cl /nologo /std:c11 /W4 /WX "/I$Installed/include" "crates/negu-ffi/tests/$Client.c" "$Installed/lib/negu.dll.lib" "/Fe:$Binary"
  & $Binary
}

$env:PYTHONUTF8 = "1"
python -B -m unittest discover -s benchmarks/experiments -p test_promotion_report.py
python -B benchmarks/experiments/p-cost.py
$Campaign = Get-ChildItem benchmarks/results -Directory -Filter "p-cost-*" | Sort-Object Name -Descending | Select-Object -First 1
Copy-Item -Recurse $Campaign.FullName $Evidence.FullName
Get-Content (Join-Path $Campaign.FullName "report.md") | Add-Content $env:GITHUB_STEP_SUMMARY

# El mismo bytecode debe conservar la salida y agotar la cuota en el mismo punto.
clang --version
cargo build --locked --release --manifest-path backends/negu-aot/Cargo.toml
if ($env:RUNNER_ARCH -eq "ARM64") {
  cargo test --locked --release --manifest-path backends/negu-aot/Cargo.toml -p negu-aot --lib emits_arm64_coff
}
cargo test --locked --manifest-path $Manifest --test transition -- --ignored --exact differential_same_image_and_budget
$Report = Get-ChildItem benchmarks/results/o5-*/results.tsv
if (@($Report).Count -ne 1 -or @(Import-Csv -Delimiter "`t" -Path $Report.FullName).Count -ne 22) {
  throw "Faltan resultados de las once imágenes con los dos emisores"
}
Copy-Item $Report.FullName "$Evidence/results.tsv"
