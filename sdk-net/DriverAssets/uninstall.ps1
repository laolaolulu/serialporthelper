[CmdletBinding()]
param(
    [switch]$RestartPorts,
    [switch]$NonInteractive,
    [switch]$WaitForExit
)

$ErrorActionPreference = 'Stop'
$ToolService = 'com-tool'
$VirtualService = 'com-virtual'
$LegacyMonitorService = 'com-monitor'
$LegacyVirtualPortService = 'com-virtual-port'
$PortsClassKey =
    'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'
$ClaimsKey = 'HKLM:\SOFTWARE\laolaolulu.serialport\ComDbClaims'

function Set-ChineseConsoleFont {
    if ([Console]::IsOutputRedirected) {
        return
    }
    if (-not ('SerialPortHelperUninstaller.ConsoleFont' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace SerialPortHelperUninstaller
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
    [void][SerialPortHelperUninstaller.ConsoleFont]::TrySetChineseFont()
}

function Test-Administrator {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    return $Principal.IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Invoke-ElevatedSelf {
    Write-Host 'Requesting administrator privileges... (正在请求管理员权限...)'
    $Arguments = @(
        '-NoLogo',
        '-NoProfile',
        '-ExecutionPolicy', 'Bypass',
        '-File', "`"$PSCommandPath`""
    )
    if ($RestartPorts) {
        $Arguments += '-RestartPorts'
    }
    if ($NonInteractive) {
        $Arguments += '-NonInteractive'
    }
    if ($WaitForExit) {
        $Arguments += '-WaitForExit'
    }

    try {
        $Process = Start-Process -FilePath 'powershell.exe' `
            -Verb RunAs -ArgumentList $Arguments -Wait -PassThru
        exit $Process.ExitCode
    } catch {
        Write-Error "Failed to request administrator privileges: $($_.Exception.Message) (请求管理员权限失败。)"
        if ($WaitForExit -and -not $NonInteractive) {
            [void](Read-Host 'Press Enter to close this window. (按 Enter 键关闭此窗口。)')
        }
        exit 1
    }
}

function Get-PortsUpperFilters {
    return @((Get-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue).UpperFilters) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}

function Get-SuiteDevices {
    return @(Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object {
            $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
            $_.InstanceId -like 'ROOT\DEVGEN\COMVIRTUAL_BUS*' -or
            $_.InstanceId -like 'ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*' -or
            $_.InstanceId -like 'COMVIRTUAL\PORT*'
        })
}

function Remove-ConfiguredVirtualPorts {
    if (-not ('SerialPortHelperUninstaller.VirtualPorts' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace SerialPortHelperUninstaller
{
    public static class VirtualPorts
    {
        private const uint GenericRead = 0x80000000;
        private const uint GenericWrite = 0x40000000;
        private const uint FileShareRead = 1;
        private const uint FileShareWrite = 2;
        private const uint OpenExisting = 3;
        private const uint IoctlQueryPorts =
            (0x8338u << 16) | (1u << 14) | (0x804u << 2);
        private const uint IoctlRemovePort =
            (0x8338u << 16) | (2u << 14) | (0x803u << 2);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode,
            SetLastError = true)]
        private static extern SafeFileHandle CreateFile(
            string fileName, uint desiredAccess, uint shareMode,
            IntPtr securityAttributes, uint creationDisposition,
            uint flagsAndAttributes, IntPtr templateFile);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool DeviceIoControl(
            SafeFileHandle device, uint controlCode,
            byte[] input, uint inputLength,
            byte[] output, uint outputLength,
            out uint bytesReturned, IntPtr overlapped);

        private static SafeFileHandle Open()
        {
            SafeFileHandle handle = CreateFile(
                @"\\.\com-virtual", GenericRead | GenericWrite,
                FileShareRead | FileShareWrite, IntPtr.Zero,
                OpenExisting, 0, IntPtr.Zero);
            if (handle.IsInvalid)
            {
                int error = Marshal.GetLastWin32Error();
                handle.Dispose();
                throw new Win32Exception(error);
            }
            return handle;
        }

        public static UInt16[] Query()
        {
            using (SafeFileHandle handle = Open())
            {
                byte[] output = new byte[8 + 256 * 24];
                uint returned;
                if (!DeviceIoControl(
                    handle, IoctlQueryPorts, new byte[0], 0,
                    output, (uint)output.Length, out returned, IntPtr.Zero))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                uint count = BitConverter.ToUInt32(output, 0);
                if (count > 256 || returned < 8 + count * 24)
                    throw new InvalidOperationException(
                        "The virtual port list returned by the driver is invalid.");
                UInt16[] ports = new UInt16[count];
                for (int index = 0; index < count; ++index)
                    ports[index] = BitConverter.ToUInt16(
                        output, 8 + index * 24);
                return ports;
            }
        }

        public static void Remove(UInt16 port)
        {
            using (SafeFileHandle handle = Open())
            {
                byte[] input = BitConverter.GetBytes(port);
                Array.Resize(ref input, 4);
                uint returned;
                if (!DeviceIoControl(
                    handle, IoctlRemovePort, input, 4,
                    new byte[0], 0, out returned, IntPtr.Zero))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
            }
        }
    }
}
'@
    }

    try {
        $Ports = @([SerialPortHelperUninstaller.VirtualPorts]::Query())
    } catch [ComponentModel.Win32Exception] {
        if ($_.Exception.NativeErrorCode -in @(2, 3)) {
            Write-Host 'The virtual COM control device is not present. (未发现虚拟 COM 控制设备。)'
            return $false
        }
        Write-Warning "Could not query configured virtual COM ports: $($_.Exception.Message) (无法查询已创建的虚拟 COM 端口。)"
        return $true
    } catch {
        Write-Warning "Could not query configured virtual COM ports: $($_.Exception.Message) (无法查询已创建的虚拟 COM 端口。)"
        return $true
    }

    if ($Ports.Count -eq 0) {
        Write-Host 'No configured virtual COM ports were found. (未发现已创建的虚拟 COM 端口。)'
        return $false
    }

    $PendingRestart = $false
    foreach ($Port in $Ports) {
        try {
            Write-Host "Removing COM$Port through the virtual bus... (正在通过虚拟总线删除 COM$Port...)"
            [SerialPortHelperUninstaller.VirtualPorts]::Remove(
                [uint16]$Port)
        } catch {
            Write-Warning "Could not remove COM$Port through the virtual bus: $($_.Exception.Message) (无法通过虚拟总线删除 COM$Port。)"
            $PendingRestart = $true
        }
    }
    Start-Sleep -Milliseconds 300
    return $PendingRestart
}

function Remove-PnpDevices {
    param(
        [object[]]$Devices = @(),
        [Parameter(Mandatory = $true)][string]$Description,
        [Parameter(Mandatory = $true)][string]$ChineseDescription
    )

    $PendingRestart = $false
    if ($Devices.Count -eq 0) {
        Write-Host "No $Description devices were found. (未发现${ChineseDescription}设备。)"
        return $false
    }
    foreach ($Device in $Devices) {
        Write-Host "Removing $($Device.InstanceId)... (正在删除 $($Device.InstanceId)...)"
        $Output = & pnputil.exe /remove-device $Device.InstanceId /subtree 2>&1
        $Output | ForEach-Object { Write-Host $_ }
        $OutputText = $Output | Out-String
        if ($LASTEXITCODE -ne 0 -or
            $OutputText -match 'reboot is needed|pending system reboot') {
            Write-Warning "Could not completely remove $($Device.InstanceId); a restart may be required. (无法完全删除 $($Device.InstanceId)，可能需要重启。)"
            $PendingRestart = $true
        }
    }
    return $PendingRestart
}

function Remove-DriverStorePackages {
    param([Parameter(Mandatory = $true)][string[]]$OriginalNames)

    $PendingRestart = $false
    $Drivers = @(Get-WindowsDriver -Online -ErrorAction SilentlyContinue |
        Where-Object {
            $Original = [IO.Path]::GetFileName($_.OriginalFileName)
            $OriginalNames -contains $Original
        })
    foreach ($Driver in $Drivers) {
        Write-Host "Removing Driver Store package $($Driver.Driver)... (正在删除驱动仓库包 $($Driver.Driver)...)"
        $Output = & pnputil.exe /delete-driver $Driver.Driver /uninstall /force 2>&1
        $Output | ForEach-Object { Write-Host $_ }
        $OutputText = $Output | Out-String
        if ($LASTEXITCODE -ne 0 -or
            $OutputText -match 'reboot is needed|pending system reboot') {
            Write-Warning "Could not completely remove Driver Store package $($Driver.Driver); a restart may be required. (无法完全删除驱动仓库包 $($Driver.Driver)，可能需要重启。)"
            $PendingRestart = $true
        }
    }
    return $PendingRestart
}

function Remove-ServiceEntry {
    param([Parameter(Mandatory = $true)][string]$Name)

    if (-not (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Name")) {
        return $false
    }

    & sc.exe query $Name 2>&1 | Out-Null
    if ($LASTEXITCODE -eq 1060) {
        Remove-Item -Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Name" `
            -Recurse -Force -ErrorAction SilentlyContinue
        return (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Name")
    }

    Write-Host "Stopping and deleting service $Name... (正在停止并删除服务 $Name...)"
    & sc.exe stop $Name 2>&1 | Out-Null
    & sc.exe delete $Name 2>&1 | Out-Null
    $DeleteExit = $LASTEXITCODE
    $Deadline = (Get-Date).AddSeconds(5)
    while ((Get-Date) -lt $Deadline -and
        (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Name")) {
        Start-Sleep -Milliseconds 100
    }
    if ($DeleteExit -ne 0 -or
        (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Name")) {
        Write-Warning "$Name is still present or pending deletion. ($Name 仍然存在或正等待删除。)"
        return $true
    }
    return $false
}

function Release-OwnedComDbClaims {
    if (-not (Test-Path $ClaimsKey)) {
        return
    }
    if (-not ('SerialPortHelperUninstaller.ComDb' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace SerialPortHelperUninstaller
{
    public static class ComDb
    {
        [DllImport("msports.dll")]
        private static extern Int32 ComDBOpen(out IntPtr database);
        [DllImport("msports.dll")]
        private static extern Int32 ComDBClose(IntPtr database);
        [DllImport("msports.dll")]
        private static extern Int32 ComDBReleasePort(
            IntPtr database, UInt32 port);

        public static Int32 Release(UInt32 port)
        {
            IntPtr database;
            Int32 status = ComDBOpen(out database);
            if (status != 0)
                return status;
            try
            {
                return ComDBReleasePort(database, port);
            }
            finally
            {
                ComDBClose(database);
            }
        }
    }
}
'@
    }

    $Claims = Get-ItemProperty -Path $ClaimsKey
    foreach ($Property in $Claims.PSObject.Properties) {
        if ($Property.Name -notmatch '^COM([1-9][0-9]{0,2})$') {
            continue
        }
        $Port = [uint32]$Matches[1]
        $Status = [SerialPortHelperUninstaller.ComDb]::Release($Port)
        if ($Status -eq 0) {
            Write-Host "Released COM$Port from the COM port database. (已从 COM 端口数据库释放 COM$Port。)"
            Remove-ItemProperty -Path $ClaimsKey -Name $Property.Name `
                -ErrorAction SilentlyContinue
        } else {
            Write-Warning "Could not release COM$Port from the COM port database (error $Status). (无法从 COM 端口数据库释放 COM$Port，错误 $Status。)"
        }
    }
    $RemainingClaims = @((Get-ItemProperty -Path $ClaimsKey).
        PSObject.Properties |
        Where-Object { $_.Name -match '^COM([1-9][0-9]{0,2})$' })
    if ($RemainingClaims.Count -eq 0) {
        Remove-Item -Path $ClaimsKey -Force -ErrorAction SilentlyContinue
    }
}

Set-ChineseConsoleFont

if (-not (Test-Administrator)) {
    Invoke-ElevatedSelf
}

Write-Host 'Uninstalling the laolaolulu.serialport driver suite... (正在卸载 laolaolulu.serialport 驱动套件...)'
$RestartRequired = $false
$HadMonitorState =
    (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ToolService") -or
    (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$LegacyMonitorService")
$HadMonitorState = $HadMonitorState -or [bool](Get-PortsUpperFilters |
    Where-Object {
        [string]::Equals($_, $ToolService,
            [StringComparison]::OrdinalIgnoreCase) -or
        [string]::Equals($_, $LegacyMonitorService,
            [StringComparison]::OrdinalIgnoreCase)
    })

if (Remove-ConfiguredVirtualPorts) {
    $RestartRequired = $true
}

$AllDevices = Get-SuiteDevices
$VirtualPorts = @($AllDevices |
    Where-Object { $_.InstanceId -like 'COMVIRTUAL\PORT*' })
if (Remove-PnpDevices -Devices $VirtualPorts `
        -Description 'virtual COM port' `
        -ChineseDescription '虚拟 COM 端口') {
    $RestartRequired = $true
}

$RootDevices = @($AllDevices |
    Where-Object { $_.InstanceId -notlike 'COMVIRTUAL\PORT*' })
if (Remove-PnpDevices -Devices $RootDevices `
        -Description 'virtual serial bus' `
        -ChineseDescription '虚拟串口总线') {
    $RestartRequired = $true
}

$Existing = Get-PortsUpperFilters
$Remaining = @($Existing | Where-Object {
        -not [string]::Equals($_, $ToolService,
            [StringComparison]::OrdinalIgnoreCase) -and
        -not [string]::Equals($_, $LegacyMonitorService,
            [StringComparison]::OrdinalIgnoreCase)
    })
if ($Remaining.Count -eq 0) {
    Remove-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue
} else {
    Set-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -Type MultiString -Value $Remaining
}

if ($RestartPorts -and $HadMonitorState) {
    Write-Warning 'Restarting all Ports-class devices; serial connections will be interrupted. (正在重启所有端口类设备，串口连接将暂时中断。)'
    $RefreshOutput = & (Join-Path $PSScriptRoot 'restart-ports.ps1') 2>&1
    $RefreshOutput | ForEach-Object { Write-Host $_ }
    if (($RefreshOutput | Out-String) -match
        'needs a restart|pending system reboot') {
        $RestartRequired = $true
    }
} elseif ($HadMonitorState) {
    $RestartRequired = $true
}

if (Remove-DriverStorePackages -OriginalNames @(
        'com_virtual.inf', 'com_tool.inf',
        'com_monitor.inf', 'com_virtual_port.inf',
        'com_virtual_bus.inf')) {
    $RestartRequired = $true
}

foreach ($Service in @(
        $VirtualService, $ToolService,
        $LegacyVirtualPortService, $LegacyMonitorService)) {
    if (Remove-ServiceEntry -Name $Service) {
        $RestartRequired = $true
    }
}

Release-OwnedComDbClaims

if ((Get-SuiteDevices).Count -ne 0) {
    Write-Warning 'Some virtual COM devices are still pending removal. (部分虚拟 COM 设备仍在等待删除。)'
    $RestartRequired = $true
}

$ExitCode = 0
if ($RestartRequired) {
    Write-Warning 'Uninstallation is complete, but Windows must be restarted to finish removing the driver. (卸载操作已完成，但必须重启 Windows 才能完成驱动删除。)'
    $ExitCode = 3010
    if (-not $NonInteractive) {
        $Answer = Read-Host 'Restart Windows now? [y/N] (是否现在重启 Windows？[y/N])'
        if ($Answer -match '^(?i:y|yes)$') {
            Restart-Computer
        }
    }
} else {
    Write-Host 'The com-tool driver suite was removed successfully; no restart is required. (com-tool 驱动套件已成功删除，无需重启。)'
}

if ($WaitForExit -and -not $NonInteractive) {
    [void](Read-Host 'Press Enter to close this window. (按 Enter 键关闭此窗口。)')
}
exit $ExitCode
