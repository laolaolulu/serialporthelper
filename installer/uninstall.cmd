@echo off
setlocal
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1" -RestartPorts -WaitForExit %*
set "UNINSTALL_RESULT=%ERRORLEVEL%"
if "%UNINSTALL_RESULT%"=="0" exit /b 0
if "%UNINSTALL_RESULT%"=="3010" exit /b 3010
for %%A in (%*) do if /i "%%~A"=="-NonInteractive" exit /b %UNINSTALL_RESULT%
echo Uninstall failed with exit code %UNINSTALL_RESULT%.
pause
exit /b %UNINSTALL_RESULT%
