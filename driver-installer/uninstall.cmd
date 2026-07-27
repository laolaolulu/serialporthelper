@echo off
setlocal
title com-monitor driver uninstaller

fltmc >nul 2>&1
if errorlevel 1 (
    echo Requesting administrator privileges...
    powershell.exe -NoProfile -ExecutionPolicy Bypass -Command "Start-Process -FilePath '%~f0' -Verb RunAs -ArgumentList '%*'"
    if errorlevel 1 (
        echo.
        echo Failed to request administrator privileges.
        pause
    )
    exit /b
)

echo Uninstalling com-monitor...
echo.
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1" -RestartPorts -DeleteService %*
set "UNINSTALL_RESULT=%ERRORLEVEL%"

echo.
if "%UNINSTALL_RESULT%"=="0" (
    echo Uninstallation completed successfully.
) else if "%UNINSTALL_RESULT%"=="3010" (
    echo Uninstallation requires a Windows restart.
) else (
    echo Uninstallation failed with exit code %UNINSTALL_RESULT%.
)
echo.
pause
exit /b %UNINSTALL_RESULT%
