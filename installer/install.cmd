@echo off
setlocal
title SerialPort.Helper driver installer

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

echo Installing the SerialPort.Helper driver suite...
echo.
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0install.ps1" %*
set "INSTALL_RESULT=%ERRORLEVEL%"

echo.
if "%INSTALL_RESULT%"=="0" (
    echo Installation completed successfully.
) else if "%INSTALL_RESULT%"=="3010" (
    echo Installation completed and requires a Windows restart.
) else (
    echo Installation failed with exit code %INSTALL_RESULT%.
)
echo.
pause
exit /b %INSTALL_RESULT%
