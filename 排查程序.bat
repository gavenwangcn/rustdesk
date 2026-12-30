@echo off
setlocal EnableExtensions
cd /d "%~dp0"

net session >nul 2>&1
if errorlevel 1 (
  echo Requesting administrator permission...
  powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
  exit /b
)

if not exist "%~dp0排查程序.ps1" (
  echo Missing 排查程序.ps1 next to this bat.
  pause
  exit /b 1
)

echo Collecting diagnostics, please wait...
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0排查程序.ps1"
echo.
echo Done. Send this folder back:
echo %USERPROFILE%\Desktop\rustdesk-diag
pause
