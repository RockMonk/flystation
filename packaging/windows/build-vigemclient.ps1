# Build ViGEmClient.dll from the official MIT-licensed source (pinned tag)
# and place it next to the release binaries. The ViGEmBus driver installer
# does NOT ship the client DLL, and the SDK repo publishes no binaries.
#
# Requirements: git, CMake, Visual Studio Build Tools (C++ workload).
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build-vigemclient.ps1
#
# Alternative without a compiler: download the ViGEmClient-x64 artifact from
# the repository's GitHub Actions (vigem-client job) and copy ViGEmClient.dll
# into target\release\.

$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")

$tag = "v1.16.18.0"
$src = "target\vigem-src"
$build = "target\vigem-build"

if (-not (Test-Path $src)) {
    git clone --depth 1 --branch $tag https://github.com/nefarius/ViGEmClient $src
    if ($LASTEXITCODE -ne 0) { throw "git clone failed" }
}

cmake -S $src -B $build -A x64 -DViGEmClient_DLL=ON
if ($LASTEXITCODE -ne 0) { throw "cmake configure failed" }
cmake --build $build --config Release --target ViGEmClientShared
if ($LASTEXITCODE -ne 0) { throw "cmake build failed" }

$dll = Join-Path $build "Release\ViGEmClient.dll"
if (-not (Test-Path $dll)) { throw "ViGEmClient.dll not produced at $dll" }

New-Item -ItemType Directory -Force target\release | Out-Null
Copy-Item $dll target\release\ -Force
Copy-Item (Join-Path $src "LICENSE") target\release\ViGEmClient-LICENSE.txt -Force
Write-Host "==> ViGEmClient.dll copied to target\release\ (MIT license alongside)"
