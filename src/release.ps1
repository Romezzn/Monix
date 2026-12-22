# Builds the ZIP for a GitHub release in target\release-zip.
# The exe needs no Visual C++ runtime and carries no paths of this PC.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
Push-Location -LiteralPath $PSScriptRoot
try {
    $version = (Select-String -LiteralPath Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME\.cargo" }
    $flags = "-Ctarget-feature=+crt-static", "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$root=monix", "--remap-path-prefix=$HOME=home", "-Clink-arg=/PDBALTPATH:Monix.pdb"
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    cargo build --release --locked --target-dir target\dist
    if ($LASTEXITCODE) { throw "cargo build failed" }
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS

    $name = "Monix-$version"
    $out = Join-Path $PSScriptRoot "target\release-zip\$name-$(Get-Date -f yyyyMMdd-HHmmss)"
    $dir = Join-Path $out $name
    New-Item -ItemType Directory -Force "$dir\licenses" | Out-Null
    Copy-Item -LiteralPath target\dist\release\Monix.exe $dir
    Copy-Item -LiteralPath "$root\themes", "$root\LICENSE" $dir -Recurse
    Copy-Item -LiteralPath pawnio\COPYING "$dir\licenses\PawnIO.Modules-COPYING.txt"
    Copy-Item -LiteralPath pawnio\README.md "$dir\licenses\PawnIO.Modules-README.md"

    # Licences of every library inside the exe.
    $used = cargo tree --locked -e normal --target x86_64-pc-windows-msvc --prefix none -f "{p}" | ForEach-Object { ($_ -split " ")[0..1] -join " " } | Sort-Object -Unique
    $all = (cargo metadata --locked --format-version 1 | ConvertFrom-Json).packages
    $text = foreach ($p in $all | Where-Object { "$($_.name) v$($_.version)" -in $used -and $_.name -ne "monix" }) {
        "=" * 70; "$($p.name) $($p.version) - $($p.license) - $($p.repository)"; ""
        Get-ChildItem -LiteralPath (Split-Path $p.manifest_path) -Recurse -File | Where-Object Name -Match '^(LICEN[CS]E|COPYING|NOTICE|OFL|UFL)' | ForEach-Object { "--- $($_.Name)"; Get-Content -LiteralPath $_.FullName -Raw }
    }
    Set-Content -LiteralPath "$dir\licenses\libraries.txt" $text -Encoding utf8

    Set-Content -LiteralPath "$dir\LEEME.txt" -Encoding utf8BOM @"
Monix $version - panel de sensores para pantallas auxiliares
https://github.com/Romezzn/Monix

1. Descomprime toda la carpeta (Monix.exe necesita la carpeta themes al lado).
2. Abre Monix.exe. Clic derecho en el panel para ver el menú.
3. Para la temperatura y el consumo de la CPU instala PawnIO
   (winget install namazso.PawnIO) y elige "Reiniciar como administrador" en el menú.
   Los FPS de los juegos también necesitan administrador.

English: unzip the whole folder and open Monix.exe. Right-click the panel for the menu.
CPU temperature needs PawnIO (winget install namazso.PawnIO) and "Restart as administrator".
"@
    $zip = Join-Path $out "$name-windows-x64.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory($dir, $zip, "Optimal", $true)
    Write-Host "ZIP=$zip"
    Write-Host "SHA256=$((Get-FileHash -LiteralPath $zip).Hash)"
} finally {
    Pop-Location
}
