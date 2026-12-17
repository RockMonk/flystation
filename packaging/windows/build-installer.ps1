# FlyStation Windows installer build (port stage W6, phase B).
# Assembles the portable staging (package.ps1), downloads the signed driver
# installers, and compiles packaging\windows\flystation.iss with Inno Setup 6.
#
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build-installer.ps1
#
# Requires: Rust toolchain, ViGEmClient.dll in target\release (build-vigemclient.ps1
# or the ViGEmClient-x64 CI artifact), Inno Setup 6 (ISCC.exe).

param([switch]$SkipBuild)

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Set-Location $root

# 1. Portable staging + ZIP (also builds release unless -SkipBuild).
# package.ps1 throws on any failure (ErrorActionPreference=Stop).
& (Join-Path $PSScriptRoot "package.ps1") -SkipBuild:$SkipBuild

$staging = Join-Path $root "target\package\FlyStation"
$drivers = Join-Path $staging "drivers"
New-Item -ItemType Directory -Force $drivers | Out-Null

# 2. Signed driver installers (official releases; redistributed unmodified).
$vigembus = Join-Path $drivers "ViGEmBus_1.22.0_x64_x86_arm64.exe"
$hidhide = Join-Path $drivers "HidHide_1.5.230_x64.exe"
if (-not (Test-Path $vigembus)) {
    Write-Host "==> download ViGEmBus 1.22.0"
    Invoke-WebRequest "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe" -OutFile $vigembus
}
if (-not (Test-Path $hidhide)) {
    Write-Host "==> download HidHide 1.5.230"
    Invoke-WebRequest "https://github.com/nefarius/HidHide/releases/download/v1.5.230.0/HidHide_1.5.230_x64.exe" -OutFile $hidhide
}

# 3. Locate ISCC.exe.
$iscc = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 (ISCC.exe) not found. Install it (winget JRSoftware.InnoSetup / choco innosetup)." }

# 4. Compile the installer.
$version = "0.1.1-alpha"
$iss = Join-Path $PSScriptRoot "flystation.iss"
Write-Host "==> compile installer with $iscc"
& $iscc "/DMyAppVersion=$version" "/DStagingDir=$staging" $iss
if ($LASTEXITCODE -ne 0) { throw "ISCC compile failed" }

Write-Host "==> done:"
Get-Item (Join-Path $root "target\package\FlyStation-Setup-x64.exe") | Select-Object FullName, Length
Get-Item (Join-Path $root "target\package\FlyStation-windows-x64.zip") | Select-Object FullName, Length
