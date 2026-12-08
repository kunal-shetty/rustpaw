# Writes latest.json, the manifest the in-app updater reads, for a release.
#   scripts/latest-json.ps1 -Version 0.2.0 -Tag v0.2.0 -Dir target/packages -Out latest.json
# Stable releases ship the MSI (-Format wix); weekly betas the NSIS setup (-Format nsis), since
# MSI versions can't carry a "-beta" suffix. The installer's .sig file comes from cargo-packager when CARGO_PACKAGER_SIGN_PRIVATE_KEY is set.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Tag,
    [string]$Dir = 'target/packages',
    [string]$Out = 'latest.json',
    [string]$Repo = 'kunal-shetty/rustpaw',
    [string]$Notes = '',
    [ValidateSet('wix', 'nsis')][string]$Format = 'wix'
)
$ErrorActionPreference = 'Stop'
$filter = if ($Format -eq 'wix') { '*.msi' } else { '*-setup.exe' }
$msi = Get-ChildItem $Dir -Filter $filter | Select-Object -First 1
if (-not $msi) { throw "no $filter in $Dir" }
$sig = "$($msi.FullName).sig"
if (-not (Test-Path $sig)) { throw "no signature $sig (set CARGO_PACKAGER_SIGN_PRIVATE_KEY)" }
$manifest = [ordered]@{
    version   = $Version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    platforms = [ordered]@{
        'windows-x86_64' = [ordered]@{
            url       = "https://github.com/$Repo/releases/download/$Tag/$([Uri]::EscapeDataString($msi.Name))"
            signature = (Get-Content $sig -Raw).Trim()
            format    = $Format
        }
    }
}
$manifest | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 $Out
Write-Host "wrote $Out for $($msi.Name)"
