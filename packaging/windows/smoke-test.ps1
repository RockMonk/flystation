# FlyStation Windows smoke test (port stages W0-W7b).
# Run on the Windows 11 test PC from the repository root:
#   powershell -ExecutionPolicy Bypass -File packaging\windows\smoke-test.ps1
#
# What it does:
#   1. checks the toolchain and (optionally) ViGEmBus / ViGEmClient.dll
#   2. cargo build --workspace --release
#   3. cargo test --workspace
#   4. headless GUI smoke with the mock backend (W0)
#   5. prints the live-test checklist (needs the physical pad)

$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")

Write-Host "==> toolchain"
rustc --version
cargo --version

Write-Host "==> ViGEmBus driver (needed for the virtual pad, W2)"
$svc = Get-Service -Name ViGEmBus -ErrorAction SilentlyContinue
if ($svc) {
    Write-Host "    ViGEmBus service: $($svc.Status)"
} else {
    Write-Warning "ViGEmBus not installed. Install ViGEmBus_1.22.0_x64_x86_arm64.exe from https://github.com/nefarius/ViGEmBus/releases (signed driver; the project is EOL but works on Windows 11)."
}

Write-Host "==> ViGEmClient.dll (must sit next to flystationd.exe)"
$dllCandidates = @(
    "target\release\ViGEmClient.dll",
    "ViGEmClient.dll"
)
$dllFound = $dllCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($dllFound) {
    Write-Host "    found: $dllFound"
} else {
    Write-Warning "ViGEmClient.dll not found. Either run packaging\windows\build-vigemclient.ps1 (needs VS Build Tools + CMake + git) or download the ViGEmClient-x64 CI artifact from the GitHub Actions run and put ViGEmClient.dll into target\release\."
}

Write-Host "==> build (release)"
cargo build --workspace --release
if ($LASTEXITCODE -ne 0) { throw "build failed" }

Write-Host "==> PE subsystem (UI must be GUI: no console window)"
# Subsystem field of the PE optional header (offset 68 for both PE32 and PE32+):
# 2 = IMAGE_SUBSYSTEM_WINDOWS_GUI, 3 = IMAGE_SUBSYSTEM_WINDOWS_CUI (console).
function Get-PESubsystem([string]$ExePath) {
    $b = [System.IO.File]::ReadAllBytes($ExePath)
    $pe = [BitConverter]::ToInt32($b, 0x3C)
    return [BitConverter]::ToInt16($b, $pe + 24 + 68)
}
$uiSub = Get-PESubsystem "target\release\flystation-ui.exe"
if ($uiSub -ne 2) { throw "flystation-ui.exe PE subsystem is $uiSub, expected 2 (GUI, no console window)" }
$cliSub = Get-PESubsystem "target\release\flystation-cli.exe"
if ($cliSub -ne 3) { throw "flystation-cli.exe PE subsystem is $cliSub, expected 3 (console)" }
Write-Host "    flystation-ui.exe: GUI (2), flystation-cli.exe: console (3) - OK"

Write-Host "==> tests"
cargo test --workspace
if ($LASTEXITCODE -ne 0) { throw "tests failed" }

Write-Host "==> GUI smoke (mock backend, headless)"
$env:FLYSTATION_UI_MOCK = "1"
cargo run -p flystation-ui --release -- --smoke
if ($LASTEXITCODE -ne 0) { throw "GUI smoke failed" }
Remove-Item Env:FLYSTATION_UI_MOCK

Write-Host ""
Write-Host "==> W0 OK. Live checklist (W1-W7, needs the Flydigi pad):"
Write-Host "    1. Put the pad in DInput mode (2.4G dongle 04b4:2412 or USB)."
Write-Host "    2. Copy ViGEmClient.dll next to target\release\flystationd.exe (if not there)."
Write-Host "    3. Start the daemon:  target\release\flystationd.exe"
Write-Host "       (or just start target\release\flystation-ui.exe - it launches the daemon)."
Write-Host "    4. W1: UI input monitor (daemon running), or stop the daemon and run"
Write-Host "       target\release\flystation-cli.exe buttons  - buttons/sticks must stream."
Write-Host "    5. W2: apply a profile with output_device = 'xinput'; in a game (or"
Write-Host "       joy.cpl) the virtual Xbox 360 pad must respond; Key/MouseButton"
Write-Host "       actions must type/click; 'Rumble response' test must vibrate the pad."
Write-Host "    6. HidHide (W4, optional): install HidHide_1.5.230_x64.exe to hide the"
Write-Host "       physical pad in virtual modes; without it games may ALSO see the"
Write-Host "       physical DInput pad (double input). An XInput pad cannot be hidden"
Write-Host "       (not HID). Config/LED writes are disabled on Windows until verified."
Write-Host "    7. W7: XInput mode and Switch Pro mode (Bluetooth) are read too;"
Write-Host "       stop the daemon gracefully with flystation-cli.exe stop (or the UI"
Write-Host "       button) so HidHide visibility and virtual pads are restored."
Write-Host "    See docs/WINDOWS.md for details."
