# FlyStation Windows portable package (port stage W6, phase A).
# Builds the release binaries and assembles a portable ZIP:
#   flystationd.exe / flystation-ui.exe / flystation-cli.exe + ViGEmClient.dll
#   + licenses + profiles + README.
#
# Run from the repository root (or anywhere; paths are resolved from the script):
#   powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1
#
# ViGEmClient.dll must already sit in target\release (run build-vigemclient.ps1
# or download the ViGEmClient-x64 CI artifact). The virtual pad needs it.

param([switch]$SkipBuild)

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Set-Location $root

$release = Join-Path $root "target\release"
$staging = Join-Path $root "target\package\FlyStation"
$zip = Join-Path $root "target\package\FlyStation-windows-x64.zip"

if (-not $SkipBuild) {
    Write-Host "==> build release"
    cargo build --workspace --release
    if ($LASTEXITCODE -ne 0) { throw "release build failed" }
} else {
    Write-Host "==> skip build (using existing target\release binaries)"
}

$dll = Join-Path $release "ViGEmClient.dll"
if (-not (Test-Path $dll)) {
    throw "ViGEmClient.dll not found in target\release. Run packaging\windows\build-vigemclient.ps1 or download the ViGEmClient-x64 CI artifact."
}

Write-Host "==> stage files"
if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
New-Item -ItemType Directory -Force $staging | Out-Null
New-Item -ItemType Directory -Force (Join-Path $staging "profiles") | Out-Null

foreach ($exe in @("flystationd.exe", "flystation-ui.exe", "flystation-cli.exe")) {
    Copy-Item (Join-Path $release $exe) $staging
}
Copy-Item $dll $staging
$lic = Join-Path $release "ViGEmClient-LICENSE.txt"
if (Test-Path $lic) { Copy-Item $lic $staging }
if (Test-Path (Join-Path $root "LICENSE")) { Copy-Item (Join-Path $root "LICENSE") $staging }
Copy-Item (Join-Path $root "profiles\*.toml") (Join-Path $staging "profiles")
# The bundled profiles are SAMPLES (audit 2026-12-18, P2-10): the daemon
# reads %APPDATA%\flystation\profiles, not the package directory. Ship a
# note so users know where to copy them.
Set-Content -Path (Join-Path $staging "profiles\README.txt") -Encoding UTF8 -Value @(
    "These profiles are samples. FlyStation reads user profiles from:",
    "  %APPDATA%\flystation\profiles",
    "Copy the ones you want there; the daemon picks them up immediately.",
    "",
    "Это образцы профилей. FlyStation читает пользовательские профили из:",
    "  %APPDATA%\flystation\profiles",
    "Скопируйте нужные туда — демон подхватит их сразу."
)
foreach ($readme in @("README.md", "README.ru.md")) {
    if (Test-Path (Join-Path $root $readme)) { Copy-Item (Join-Path $root $readme) $staging }
}
if (Test-Path (Join-Path $root "docs\WINDOWS.md")) {
    Copy-Item (Join-Path $root "docs\WINDOWS.md") $staging
}

Write-Host "==> zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path (Join-Path $staging "*") -DestinationPath $zip
Write-Host "==> done: $zip"
Get-Item $zip | Select-Object FullName, Length
