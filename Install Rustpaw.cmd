@echo off
rem Double-click to build, install and launch Rustpaw (adds Desktop + Start Menu shortcuts and starts with Windows).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" -Autostart
echo.
pause
