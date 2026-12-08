# Signs one file with Authenticode. cargo-packager calls this for rustpaw.exe and each installer.
#
# Needs, in the environment (GitHub secrets in CI):
#   SIGN_CERT_PFX_BASE64   the code-signing certificate (.pfx), base64-encoded
#   SIGN_CERT_PASSWORD     its password
# Without them the file is left unsigned and the build carries on (SmartScreen will warn).
param([Parameter(Mandatory = $true)][string]$File)
$ErrorActionPreference = 'Stop'

if (-not $env:SIGN_CERT_PFX_BASE64) {
    Write-Warning "No signing certificate configured; leaving $File unsigned."
    exit 0
}

$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending | Select-Object -First 1
if (-not $signtool) { throw 'signtool.exe not found (install the Windows SDK).' }

$pfx = Join-Path $env:RUNNER_TEMP 'rustpaw-sign.pfx'
if (-not $env:RUNNER_TEMP) { $pfx = Join-Path $env:TEMP 'rustpaw-sign.pfx' }
[IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:SIGN_CERT_PFX_BASE64))
try {
    & $signtool.FullName sign /f $pfx /p $env:SIGN_CERT_PASSWORD /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /d 'Rustpaw' $File
    if ($LASTEXITCODE -ne 0) { throw "signtool failed on $File" }
} finally {
    Remove-Item $pfx -Force -ErrorAction SilentlyContinue
}
