# Builds Monix in release mode and places Monix.exe in the project root.
$ErrorActionPreference = "Stop"
Push-Location -LiteralPath $PSScriptRoot
try {
    cargo build --release
    Copy-Item -LiteralPath "target\release\Monix.exe" -Destination (Join-Path (Split-Path $PSScriptRoot) "Monix.exe") -Force
    Write-Host "Monix.exe ready in $(Split-Path $PSScriptRoot)"
} finally {
    Pop-Location
}
