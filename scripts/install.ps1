# Rustpaw installer: builds (if needed), installs to %LOCALAPPDATA%\Rustpaw, adds Desktop and
# Start Menu shortcuts, optionally turns on "Start with Windows", and launches Rusty.
#   powershell -ExecutionPolicy Bypass -File scripts\install.ps1 [-NoBuild] [-Autostart] [-Uninstall]
param([switch]$NoBuild, [switch]$Autostart, [switch]$Uninstall)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$dest = Join-Path $env:LOCALAPPDATA 'Rustpaw'
$exe = Join-Path $dest 'rustpaw.exe'
$desktopLnk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Rustpaw.lnk'
$startLnk = Join-Path ([Environment]::GetFolderPath('Programs')) 'Rustpaw.lnk'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

Get-Process rustpaw -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 300

if ($Uninstall) {
    Remove-Item $desktopLnk, $startLnk -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path $runKey -Name 'Rustpaw' -ErrorAction SilentlyContinue
    Remove-Item $dest -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host 'Rustpaw removed. Your settings stay in %APPDATA%\Rustpaw (delete that folder to forget everything).'
    exit 0
}

$built = Join-Path $root 'target\release\rustpaw.exe'
if (-not $NoBuild) {
    if (Get-Command cargo -ErrorAction SilentlyContinue) {
        $mingw = 'C:\Kunal\.mingw64\bin'
        if (Test-Path $mingw) { $env:PATH = "$mingw;$env:PATH" }
        Write-Host 'Building Rustpaw (release)...'
        Push-Location $root
        try { cargo build --release -p rustpaw; if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' } } finally { Pop-Location }
    } elseif (-not (Test-Path $built)) {
        throw 'No Rust toolchain found and no prebuilt target\release\rustpaw.exe. Install Rust from https://rustup.rs and run this again.'
    }
}
if (-not (Test-Path $built)) { throw "Missing $built" }

New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item $built $exe -Force

$shell = New-Object -ComObject WScript.Shell
foreach ($lnk in @($desktopLnk, $startLnk)) {
    $s = $shell.CreateShortcut($lnk)
    $s.TargetPath = $exe
    $s.WorkingDirectory = $dest
    $s.IconLocation = "$exe,0"
    $s.Description = 'Rusty the desktop cat'
    $s.Save()
}

if ($Autostart) {
    Set-ItemProperty -Path $runKey -Name 'Rustpaw' -Value "`"$exe`""
}

Start-Process $exe
Write-Host ''
Write-Host "Installed to $dest"
Write-Host 'Shortcuts: Desktop and Start Menu -> Rustpaw'
Write-Host 'Rusty is running. Press Ctrl+Space to talk to him; right-click the tray icon for options.'
