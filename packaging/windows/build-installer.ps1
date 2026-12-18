# FlyStation Windows installer build (port stage W6, phase B).
# Assembles the portable staging (package.ps1), downloads the signed driver
# installers (SHA256-verified against pinned release hashes), and compiles
# packaging\windows\flystation.iss with Inno Setup 6.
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
# SHA256 pinned from the official release assets (audit 2026-12-18, P2-10):
# a corrupted/tampered download must never reach the installer. An existing
# file with a wrong hash is re-downloaded once, then re-verified.
$driverHashes = @{
    "ViGEmBus_1.22.0_x64_x86_arm64.exe" = "89220a7865076b342892f98865f3499fb7c4cfd673159e89d352c360fd014c6a"
    "HidHide_1.5.230_x64.exe"           = "f4bbbcb82e6258641b887c74bc81c4c5f66e4aa811808dfc304347687b7605f6"
}
function Get-VerifiedDriver([string]$Url, [string]$Path, [string]$Sha256) {
    if (Test-Path $Path) {
        $have = (Get-FileHash $Path -Algorithm SHA256).Hash.ToLower()
        if ($have -eq $Sha256) { return }
        Write-Warning "SHA256 mismatch for $Path (have $have) - re-downloading"
        Remove-Item -Force $Path
    }
    Write-Host "==> download $([System.IO.Path]::GetFileName($Path))"
    Invoke-WebRequest $Url -OutFile $Path
    $have = (Get-FileHash $Path -Algorithm SHA256).Hash.ToLower()
    if ($have -ne $Sha256) {
        throw "SHA256 mismatch for $Path after download: expected $Sha256, got $have"
    }
}
Get-VerifiedDriver "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe" `
    (Join-Path $drivers "ViGEmBus_1.22.0_x64_x86_arm64.exe") $driverHashes["ViGEmBus_1.22.0_x64_x86_arm64.exe"]
Get-VerifiedDriver "https://github.com/nefarius/HidHide/releases/download/v1.5.230.0/HidHide_1.5.230_x64.exe" `
    (Join-Path $drivers "HidHide_1.5.230_x64.exe") $driverHashes["HidHide_1.5.230_x64.exe"]

# 3. Locate ISCC.exe.
$iscc = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 (ISCC.exe) not found. Install it (winget JRSoftware.InnoSetup / choco innosetup)." }

# 4. Compile the installer. Version comes from the workspace Cargo.toml
# (audit 2026-12-18, P2-10 - was hardcoded here and drifted from releases).
$cargoToml = Get-Content (Join-Path $root "Cargo.toml") -Raw
if ($cargoToml -match '(?s)\[workspace\.package\][^\[]*?version\s*=\s*"([^"]+)"') {
    $version = $Matches[1]
} else {
    throw "cannot read [workspace.package] version from Cargo.toml"
}
$iss = Join-Path $PSScriptRoot "flystation.iss"
Write-Host "==> compile installer $version with $iscc"
& $iscc "/DMyAppVersion=$version" "/DStagingDir=$staging" $iss
if ($LASTEXITCODE -ne 0) { throw "ISCC compile failed" }

Write-Host "==> done:"
Get-Item (Join-Path $root "target\package\FlyStation-Setup-x64.exe") | Select-Object FullName, Length
Get-Item (Join-Path $root "target\package\FlyStation-windows-x64.zip") | Select-Object FullName, Length
