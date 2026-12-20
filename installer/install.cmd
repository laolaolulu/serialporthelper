@echo off
setlocal
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" -WaitForExit %*
set "INSTALL_RESULT=%ERRORLEVEL%"
exit /b %INSTALL_RESULT%
