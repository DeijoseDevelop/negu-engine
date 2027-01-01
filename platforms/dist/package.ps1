# Empaqueta artefactos P0 de Negu Engine para Windows (MSVC).
# Uso: ./platforms/dist/package.ps1 -BuildDir target/release -OutDir dist [-Version 0.1.0]
param(
  [Parameter(Mandatory = $true)][string]$BuildDir,
  [Parameter(Mandatory = $true)][string]$OutDir,
  [string]$Version = "",
  [string]$PerformanceProbe = ""
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path

if ([string]::IsNullOrEmpty($Version)) {
  $Line = Select-String -Path (Join-Path $RepoRoot "Cargo.toml") -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
  $Version = $Line.Matches[0].Groups[1].Value
}

$Arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "aarch64" } else { "x86_64" }
$PkgName = "negu-$Version-windows-$Arch"
if ($PerformanceProbe) {
  $PkgName = "negu-performance-experimental-$Version-windows-$Arch"
}
$StageDir = Join-Path ([System.IO.Path]::GetTempPath()) ("negu-stage-" + [System.Guid]::NewGuid().ToString("N"))
$PkgRoot = Join-Path $StageDir $PkgName

try {
  New-Item -ItemType Directory -Force -Path `
    (Join-Path $PkgRoot "bin"), `
    (Join-Path $PkgRoot "lib\cmake\Negu"), `
    (Join-Path $PkgRoot "include"), `
    (Join-Path $PkgRoot "share\negu\examples"), `
    $OutDir | Out-Null

  Copy-Item (Join-Path $BuildDir "negu.exe") (Join-Path $PkgRoot "bin\negu.exe")
  Copy-Item (Join-Path $BuildDir "negu.dll") (Join-Path $PkgRoot "lib\negu.dll")
  Copy-Item (Join-Path $BuildDir "negu.dll.lib") (Join-Path $PkgRoot "lib\negu.dll.lib")
  Copy-Item (Join-Path $BuildDir "negu.lib") (Join-Path $PkgRoot "lib\negu.lib")
  Copy-Item (Join-Path $RepoRoot "crates\negu-ffi\include\negu.h") (Join-Path $PkgRoot "include\negu.h")
  Copy-Item (Join-Path $RepoRoot "sdk\cpp\include\negu.hpp") (Join-Path $PkgRoot "include\negu.hpp")
  Copy-Item (Join-Path $RepoRoot "sdk\c\examples\lifecycle.c") (Join-Path $PkgRoot "share\negu\examples\lifecycle.c")
  Copy-Item (Join-Path $RepoRoot "sdk\c\examples\interop.c") (Join-Path $PkgRoot "share\negu\examples\interop.c")
  Copy-Item (Join-Path $RepoRoot "sdk\cpp\examples\lifecycle.cpp") (Join-Path $PkgRoot "share\negu\examples\lifecycle.cpp")
  Copy-Item (Join-Path $RepoRoot "sdk\cpp\examples\interop.cpp") (Join-Path $PkgRoot "share\negu\examples\interop.cpp")
  Copy-Item (Join-Path $RepoRoot "platforms\cmake\NeguConfig.cmake") (Join-Path $PkgRoot "lib\cmake\Negu\NeguConfig.cmake")
  Copy-Item (Join-Path $RepoRoot "README.md") (Join-Path $PkgRoot "README.md")

  if ($PerformanceProbe) {
    Copy-Item -LiteralPath $PerformanceProbe -Destination (Join-Path $PkgRoot "bin\negu-performance.exe")
    Copy-Item (Join-Path $RepoRoot "docs\performance.md") (Join-Path $PkgRoot "PERFORMANCE.md")
  }

  $ZipPath = Join-Path (Resolve-Path $OutDir).Path "$PkgName.zip"
  if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
  Compress-Archive -Path $PkgRoot -DestinationPath $ZipPath

  $Hash = (Get-FileHash -Algorithm SHA256 -Path $ZipPath).Hash.ToLower()
  "$Hash  $PkgName.zip" | Set-Content -Encoding ascii -Path (Join-Path $OutDir "SHA256SUMS.txt")
  Write-Host "Paquete generado: $ZipPath"
}
finally {
  if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
}
