@echo off
setlocal
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1" -RestartPorts -WaitForExit %*
set "UNINSTALL_RESULT=%ERRORLEVEL%"
exit /b %UNINSTALL_RESULT%
