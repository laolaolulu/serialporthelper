REM 脚本职责：设置稳定的批处理环境并调用对应 PowerShell 安装或卸载入口。

@echo off
setlocal
powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0uninstall.ps1" -RestartPorts -WaitForExit %*
set "UNINSTALL_RESULT=%ERRORLEVEL%"
exit /b %UNINSTALL_RESULT%
