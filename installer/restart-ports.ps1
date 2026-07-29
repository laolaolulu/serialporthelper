[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

function Set-ChineseConsoleFont {
    if ([Console]::IsOutputRedirected) {
        return
    }
    if (-not ('SerialPortHelperPortRefresh.ConsoleFont' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace SerialPortHelperPortRefresh
{
    public static class ConsoleFont
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct Coord
        {
            public Int16 X;
            public Int16 Y;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct ConsoleFontInfoEx
        {
            public UInt32 Size;
            public UInt32 FontIndex;
            public Coord FontSize;
            public UInt32 FontFamily;
            public UInt32 FontWeight;

            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
            public string FaceName;
        }

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr GetStdHandle(Int32 handle);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetCurrentConsoleFontEx(
            IntPtr output, bool maximumWindow,
            ref ConsoleFontInfoEx information);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool SetCurrentConsoleFontEx(
            IntPtr output, bool maximumWindow,
            ref ConsoleFontInfoEx information);

        public static bool TrySetChineseFont()
        {
            IntPtr output = GetStdHandle(-11);
            ConsoleFontInfoEx information = new ConsoleFontInfoEx();
            information.Size =
                (UInt32)Marshal.SizeOf(typeof(ConsoleFontInfoEx));
            if (!GetCurrentConsoleFontEx(
                    output, false, ref information))
                return false;

            string[] candidates = { "新宋体", "NSimSun" };
            foreach (string candidate in candidates)
            {
                information.FaceName = candidate;
                information.FontFamily = 54;
                information.FontWeight = 400;
                if (SetCurrentConsoleFontEx(
                        output, false, ref information))
                    return true;
            }
            return false;
        }
    }
}
'@
    }
    [void][SerialPortHelperPortRefresh.ConsoleFont]::TrySetChineseFont()
}

function Assert-Administrator {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run this script from an elevated PowerShell window. (请在管理员 PowerShell 窗口中运行此脚本。)'
    }
}

Set-ChineseConsoleFont
Assert-Administrator

try {
    $Devices = @(Get-PnpDevice -Class Ports -PresentOnly -ErrorAction Stop |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_.InstanceId) })
} catch {
    if ($_.FullyQualifiedErrorId -like 'CmdletizationQuery_NotFound*') {
        $Devices = @()
    } else {
        throw
    }
}

if ($Devices.Count -eq 0) {
    Write-Host 'No present Ports-class devices were found. (未发现当前存在的端口类设备。)'
    return
}

$Failures = @()
$PendingReboot = @()
foreach ($Device in $Devices) {
    Write-Host "Restarting $($Device.InstanceId) ($($Device.FriendlyName))... (正在重启该端口设备...)"
    $Output = & pnputil.exe /restart-device $Device.InstanceId 2>&1
    $Output | ForEach-Object { Write-Host $_ }
    $ExitCode = $LASTEXITCODE
    $OutputText = ($Output | Out-String)
    if ($OutputText -match 'System reboot is needed|pending system reboot') {
        $PendingReboot += $Device.InstanceId
    } elseif ($ExitCode -ne 0) {
        $Failures += $Device.InstanceId
    }
}

if ($Failures.Count -ne 0) {
    throw "Failed to restart Ports device(s): $($Failures -join ', ') (重启端口设备失败。)"
}

if ($PendingReboot.Count -ne 0) {
    Write-Warning "Windows needs a restart to finish refreshing Ports device(s): $($PendingReboot -join ', ') (Windows 需要重启才能完成端口设备刷新。)"
} else {
    Write-Host "Restarted $($Devices.Count) Ports-class device(s). (已重启 $($Devices.Count) 个端口类设备。)"
}
