# Build ViGEmClient.dll from the official MIT-licensed source (pinned commit
# of the archived master) and place it next to the release binaries. The
# ViGEmBus driver installer does NOT ship the client DLL, and the SDK repo
# publishes no binaries.
#
# Requirements: git, CMake, Visual Studio Build Tools (C++ workload).
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build-vigemclient.ps1
#
# Alternative without a compiler: download the ViGEmClient-x64 artifact from
# the repository's GitHub Actions (vigem-client job) and copy ViGEmClient.dll
# into target\release\.

$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")

# Pinned commit of the archived (immutable) master; the old release tags
# predate the CMake build.
$sha = "b66d02d57e32cc8595369c53418b843e958649b4"
$src = "target\vigem-src"
$build = "target\vigem-build"

if (-not (Test-Path $src)) {
    git clone --depth 1 https://github.com/nefarius/ViGEmClient $src
    if ($LASTEXITCODE -ne 0) { throw "git clone failed" }
}
$head = git -C $src rev-parse HEAD
if ($head -ne $sha) { throw "ViGEmClient master moved: expected pinned $sha, got $head" }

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
