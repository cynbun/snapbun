# Builds the release exe and the setup installer into dist\.
# Usage (from anywhere):  powershell -ExecutionPolicy Bypass -File installer\windows\build.ps1

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Write-Host "Building version $version"

cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$candidates = @(
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
)
$iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($cmd) { $iscc = $cmd.Source }
}
if (-not $iscc) {
    throw "Inno Setup not found. Install it with: winget install JRSoftware.InnoSetup"
}

& $iscc "/DAppVersion=$version" "installer\windows\snapbun.iss"
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }
Get-ChildItem dist\*setup.exe | Select-Object Name, @{n = "KB"; e = { [math]::Round($_.Length / 1KB) } }
