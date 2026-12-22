@echo off
setlocal
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0repair-port-name.ps1" -RepairAndTest
set "rc=%errorlevel%"
pause
exit /b %rc%
