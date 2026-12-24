# 脚本职责：执行 installer\uninstall.ps1 对应的驱动构建、安装、卸载或设备维护流程。

[CmdletBinding()]
param(
    [switch]$RestartPorts,
    [switch]$NonInteractive,
    [switch]$WaitForExit
)

# 变量 $ErrorActionPreference：保存当前处理步骤所需的中间值。
$ErrorActionPreference = 'Stop'
$ToolService = 'com-tool'
$VirtualService = 'com-virtual'
$PortsClassKey =
    'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'
$ClaimsKey = 'HKLM:\SOFTWARE\laolaolulu.serialport\ComDbClaims'

# 函数 Set-ChineseConsoleFont：更新对应配置或运行状态。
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

# 函数 Test-Administrator：检查输入或当前状态是否满足约束。
function Test-Administrator {
    # 变量 $Identity：保存当前处理步骤所需的中间值。
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    # 变量 $Principal：保存当前处理步骤所需的中间值。
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    return $Principal.IsInRole(
        [Security.Principal.WindowsBuiltInRole]::Administrator)
}

# 函数 Invoke-ElevatedSelf：封装对应处理步骤，并集中管理其状态与错误边界。
function Invoke-ElevatedSelf {
    Write-Host 'Requesting administrator privileges... (正在请求管理员权限...)'
    # 变量 $Arguments：保存当前处理步骤所需的中间值。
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
        # 变量 $Process：保存当前处理步骤所需的中间值。
        $Process = Start-Process -FilePath 'powershell.exe' `
            -Verb RunAs -ArgumentList $Arguments -Wait -PassThru
        exit $Process.ExitCode
    } catch {
        throw "Failed to request administrator privileges: $($_.Exception.Message)"
    }
}

# 函数 Get-PortsUpperFilters：查询并返回对应状态或标识值。
function Get-PortsUpperFilters {
    return @((Get-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue).UpperFilters) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}

function Get-SuiteDevices {
    return @(Get-PnpDevice -ErrorAction Stop |
        Where-Object {
            $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
            $_.InstanceId -like 'ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*' -or
            $_.InstanceId -like 'COMVIRTUAL\PORT*'
        })
}

# 函数 Remove-ConfiguredVirtualPorts：移除指定对象并清理关联状态。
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
            (0x8338u << 16) | (1u << 14) | (0x803u << 2);
        private const uint IoctlRemovePort =
            (0x8338u << 16) | (2u << 14) | (0x802u << 2);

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
        # 变量 $Ports：保存当前处理步骤所需的中间值。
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

    # 变量 $PendingRestart：保存当前处理步骤所需的中间值。
    $PendingRestart = $false
    foreach ($Port in $Ports) {
        try {
            Write-Host "Removing COM$Port through the virtual bus... (正在通过虚拟总线删除 COM$Port...)"
            [SerialPortHelperUninstaller.VirtualPorts]::Remove(
                [uint16]$Port)
        } catch {
            Write-Warning "Could not remove COM$Port through the virtual bus: $($_.Exception.Message) (无法通过虚拟总线删除 COM$Port。)"
            # 变量 $PendingRestart：保存当前处理步骤所需的中间值。
            $PendingRestart = $true
        }
    }
    Start-Sleep -Milliseconds 300
    return $PendingRestart
}

# 函数 Remove-PnpDevices：移除指定对象并清理关联状态。
function Remove-PnpDevices {
    param(
        [object[]]$Devices = @(),
        [Parameter(Mandatory = $true)][string]$Description,
        [Parameter(Mandatory = $true)][string]$ChineseDescription
    )

    # 变量 $PendingRestart：保存当前处理步骤所需的中间值。
    $PendingRestart = $false
    if ($Devices.Count -eq 0) {
        Write-Host "No $Description devices were found. (未发现${ChineseDescription}设备。)"
        return $false
    }
    foreach ($Device in $Devices) {
        Write-Host "Removing $($Device.InstanceId)... (正在删除 $($Device.InstanceId)...)"
        # 变量 $Output：保存当前处理的二进制数据或缓冲区。
        $Output = & pnputil.exe /remove-device $Device.InstanceId /subtree 2>&1
        $code = $LASTEXITCODE
        $Output | ForEach-Object { Write-Host $_ }
        # 变量 $OutputText：保存名称、路径或文本配置值。
        $OutputText = $Output | Out-String
        if ($code -eq 3010 -or
            $OutputText -match 'reboot is needed|pending system reboot|需要重新启动系统|需要重启系统') {
            Write-Warning "Could not completely remove $($Device.InstanceId); a restart may be required. (无法完全删除 $($Device.InstanceId)，可能需要重启。)"
            # 变量 $PendingRestart：保存当前处理步骤所需的中间值。
            $PendingRestart = $true
        } elseif ($code -ne 0) {
            throw "PnPUtil 移除 $($Device.InstanceId) 失败，错误码 $code。"
        }
    }
    return $PendingRestart
}

# 函数 Remove-DriverStorePackages：移除指定对象并清理关联状态。
function Remove-DriverStorePackages {
    param([Parameter(Mandatory = $true)][string[]]$OriginalNames)

    # 变量 $PendingRestart：保存当前处理步骤所需的中间值。
    $PendingRestart = $false
    # 变量 $Drivers：保存当前处理步骤所需的中间值。
    $Drivers = @(Get-WindowsDriver -Online -ErrorAction Stop |
        Where-Object {
            # 变量 $Original：保存当前处理步骤所需的中间值。
            $Original = [IO.Path]::GetFileName($_.OriginalFileName)
            $OriginalNames -contains $Original
        })
    foreach ($Driver in $Drivers) {
        Write-Host "Removing Driver Store package $($Driver.Driver)... (正在删除驱动仓库包 $($Driver.Driver)...)"
        # 变量 $Output：保存当前处理的二进制数据或缓冲区。
        $Output = & pnputil.exe /delete-driver $Driver.Driver /uninstall 2>&1
        $code = $LASTEXITCODE
        $Output | ForEach-Object { Write-Host $_ }
        # 变量 $OutputText：保存名称、路径或文本配置值。
        $OutputText = $Output | Out-String
        if ($code -eq 3010 -or
            $OutputText -match 'reboot is needed|pending system reboot|需要重新启动系统|需要重启系统') {
            Write-Warning "Could not completely remove Driver Store package $($Driver.Driver); a restart may be required. (无法完全删除驱动仓库包 $($Driver.Driver)，可能需要重启。)"
            # 变量 $PendingRestart：保存当前处理步骤所需的中间值。
            $PendingRestart = $true
        } elseif ($code -ne 0) {
            throw "PnPUtil 移除 $($Driver.Driver) 失败，错误码 $code。"
        }
    }
    return $PendingRestart
}

# 函数 Remove-ServiceEntry：移除指定对象并清理关联状态。
function Remove-ServiceEntry {
    param([Parameter(Mandatory = $true)][string]$Name)

    # SCM owns the service key. Never remove it while a driver is unloading.
    & sc.exe query $Name 2>&1 | Out-Null
    $state = $LASTEXITCODE
    if ($state -eq 1060) { return $false }
    if ($state -notin 0,1072) { throw "查询服务 $Name 失败，SC 错误码 $state。" }

    $stopCode = 0
    if ($state -eq 0) {
        & sc.exe stop $Name 2>&1 | Out-Null
        $stopCode = $LASTEXITCODE
        if ($stopCode -eq 1060) { return $false }
        & sc.exe delete $Name 2>&1 | Out-Null
        $deleteCode = $LASTEXITCODE
        if ($deleteCode -eq 1060) { return $false }
        if ($deleteCode -notin 0,1072) {
            throw "删除服务 $Name 失败，SC 错误码 $deleteCode。"
        }
    }

    Write-Host "等待 $Name 释放，若有串口调试程序正在运行，请关闭它。"
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        & sc.exe query $Name 2>&1 | Out-Null
        $state = $LASTEXITCODE
        if ($state -eq 1060) { return $false }
        if ($state -notin 0,1072) { throw "复查服务 $Name 失败，SC 错误码 $state。" }
        if ($timer.ElapsedMilliseconds -ge 15000) { break }
        Start-Sleep -Milliseconds 500
    } while ($true)
    Write-Warning "$Name 仍待删除（停止返回码 $stopCode，查询返回码 $state）。"
    return $true
}

function Update-DetachedPorts {
    try {
        $ports = @(Get-PnpDevice -Class Ports -PresentOnly -ErrorAction Stop)
    } catch {
        if ($_.FullyQualifiedErrorId -like 'CmdletizationQuery_NotFound*') { return $false }
        throw
    }
    $pending = $false
    foreach ($port in $ports) {
        $id = $port.InstanceId
        if ($port.ConfigManagerErrorCode -eq 14) { $pending = $true; continue }
        if ($port.Status -ne 'OK') { continue }
        try {
            $stack = (Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_Stack -ErrorAction Stop).Data
            if (-not $stack) { throw '驱动栈为空' }
            if ($stack -notcontains "\Driver\$ToolService") { continue }
            if (-not $RestartPorts) {
                Write-Warning "$id 仍挂载监控驱动，请重新插拔设备或使用 -RestartPorts。"
                continue
            }
            Write-Warning "正在刷新 $id，当前串口连接可能中断。"
            $result = & pnputil.exe /restart-device $id 2>&1
            $code = $LASTEXITCODE
            $result | ForEach-Object { Write-Host $_ }
            if ($code -eq 3010 -or ($result -join ' ') -match 'reboot is needed|pending system reboot|需要重新启动系统|需要重启系统') {
                $pending = $true
            } elseif ($code -ne 0) {
                Write-Warning "$id 刷新失败（$code），请关闭占用串口的应用。"
            }
        } catch {
            Write-Warning "无法刷新 $id，稍后将复查服务状态。$($_.Exception.Message)"
        }
    }
    return $pending
}

# 函数 Release-OwnedComDbClaims：释放持有的句柄、内存或同步资源。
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

    # 变量 $Claims：保存当前处理步骤所需的中间值。
    $Claims = Get-ItemProperty -Path $ClaimsKey
    foreach ($Property in $Claims.PSObject.Properties) {
        if ($Property.Name -notmatch '^COM([1-9][0-9]{0,2})$') {
            continue
        }
        # 变量 $Port：保存当前对象的编号、位置或唯一标识。
        $Port = [uint32]$Matches[1]
        # 变量 $Status：保存操作返回的状态码或结果。
        $Status = [SerialPortHelperUninstaller.ComDb]::Release($Port)
        if ($Status -eq 0) {
            Write-Host "Released COM$Port from the COM port database. (已从 COM 端口数据库释放 COM$Port。)"
            Remove-ItemProperty -Path $ClaimsKey -Name $Property.Name `
                -ErrorAction SilentlyContinue
        } else {
            Write-Warning "Could not release COM$Port from the COM port database (error $Status). (无法从 COM 端口数据库释放 COM$Port，错误 $Status。)"
        }
    }
    # 变量 $RemainingClaims：保存当前处理步骤所需的中间值。
    $RemainingClaims = @((Get-ItemProperty -Path $ClaimsKey).
        PSObject.Properties |
        Where-Object { $_.Name -match '^COM([1-9][0-9]{0,2})$' })
    if ($RemainingClaims.Count -eq 0) {
        Remove-Item -Path $ClaimsKey -Force -ErrorAction SilentlyContinue
    }
}

trap {
    $Failure = $_
    $ErrorActionPreference = 'Continue'
    $Details = "Uninstall failed: $($Failure.Exception.Message)`r`n$($Failure.InvocationInfo.PositionMessage)`r`n$($Failure.ScriptStackTrace)"
    Write-Error -Message $Details -ErrorAction Continue
    if (-not $NonInteractive) {
        try {
            $Log = Join-Path ([IO.Path]::GetTempPath()) ("serialport-uninstall-{0:yyyyMMdd-HHmmss}-{1}.log" -f (Get-Date), $PID)
            Set-Content -LiteralPath $Log -Value $Details -Encoding UTF8 -ErrorAction Stop
            Write-Host "Error log: $Log"
        } catch {
            Write-Warning "Cannot save error log: $($_.Exception.Message)"
        }
        [void](Read-Host 'Press Enter to close this window.')
    }
    exit 1
}

Set-ChineseConsoleFont

if (-not (Test-Administrator)) {
    Invoke-ElevatedSelf
}

Write-Host 'Uninstalling the laolaolulu.serialport driver suite... (正在卸载 laolaolulu.serialport 驱动套件...)'
# 变量 $RestartRequired：记录对应条件或生命周期状态。
# 取消等待中的手动安装，避免卸载后下次登录又重新安装，同时清理所有暂存目录。
if (-not $NonInteractive) {
    $resumeKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce'
    if ((Test-Path -LiteralPath $resumeKey) -and
        ((Get-Item -LiteralPath $resumeKey).GetValueNames() -contains 'SerialPortHelperResume')) {
        Remove-ItemProperty -LiteralPath $resumeKey -Name SerialPortHelperResume
        Write-Host '已取消重启后继续安装。'
    }
    $programFiles = [Environment]::GetFolderPath('ProgramFiles')
    foreach ($stageDir in @(Get-ChildItem -LiteralPath $programFiles -Directory -Filter 'SerialPortHelper-*' -ErrorAction SilentlyContinue)) {
        if ($stageDir.Name -match '^SerialPortHelper-[0-9a-f]{32}$' -and
            $stageDir.FullName -ne $PSScriptRoot -and
            -not ($stageDir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $stageDir.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
$RestartRequired = $false
$HadMonitorState =
    (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ToolService") -or
    [bool](Get-PortsUpperFilters |
        Where-Object {
            [string]::Equals($_, $ToolService, [StringComparison]::OrdinalIgnoreCase)
        })

if (Remove-ConfiguredVirtualPorts) {
    Write-Warning '控制接口清理未完成，将通过 PnP 移除设备并复查。'
}

# 变量 $AllDevices：保存当前处理步骤所需的中间值。
$AllDevices = Get-SuiteDevices
# 变量 $VirtualPorts：保存当前处理步骤所需的中间值。
$VirtualPorts = @($AllDevices |
    Where-Object { $_.InstanceId -like 'COMVIRTUAL\PORT*' })
if (Remove-PnpDevices -Devices $VirtualPorts `
        -Description 'virtual COM port' `
        -ChineseDescription '虚拟 COM 端口') {
    # 变量 $RestartRequired：记录对应条件或生命周期状态。
    $RestartRequired = $true
}

# 变量 $RootDevices：保存当前处理步骤所需的中间值。
$RootDevices = @($AllDevices |
    Where-Object { $_.InstanceId -notlike 'COMVIRTUAL\PORT*' })
if (Remove-PnpDevices -Devices $RootDevices `
        -Description 'virtual serial bus' `
        -ChineseDescription '虚拟串口总线') {
    # 变量 $RestartRequired：记录对应条件或生命周期状态。
    $RestartRequired = $true
}

$Existing = Get-PortsUpperFilters
$Remaining = @($Existing | Where-Object {
        -not [string]::Equals($_, $ToolService, [StringComparison]::OrdinalIgnoreCase)
    })
if ($Remaining.Count -eq 0) {
    Remove-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue
} else {
    Set-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -Type MultiString -Value $Remaining
}

if ($HadMonitorState -and (Update-DetachedPorts)) {
    $RestartRequired = $true
}

if (Remove-DriverStorePackages -OriginalNames @('com_virtual.inf', 'com_tool.inf')) {
    $RestartRequired = $true
}

foreach ($Service in @($VirtualService, $ToolService)) {
    if (Remove-ServiceEntry -Name $Service) {
        $RestartRequired = $true
    }
}

Release-OwnedComDbClaims
$AppRegistryKey = Split-Path -Parent $ClaimsKey
if ((Test-Path -LiteralPath $AppRegistryKey) -and
    @(Get-ChildItem -LiteralPath $AppRegistryKey -ErrorAction SilentlyContinue).Count -eq 0 -and
    @((Get-Item -LiteralPath $AppRegistryKey -ErrorAction SilentlyContinue).Property).Count -eq 0) {
    Remove-Item -LiteralPath $AppRegistryKey -Force -ErrorAction SilentlyContinue
}

if (-not $NonInteractive) {
    $RemovedCerts = 0
    foreach ($Store in @('Cert:\LocalMachine\Root', 'Cert:\LocalMachine\TrustedPublisher')) {
        foreach ($Cert in @(Get-ChildItem -Path $Store -ErrorAction SilentlyContinue |
                Where-Object { $_.Subject -eq 'CN=WDRLocalTestCert' })) {
            Remove-Item -LiteralPath $Cert.PSPath -ErrorAction SilentlyContinue
            $RemovedCerts++
        }
    }
    if ($RemovedCerts -gt 0) {
        Write-Host "已移除 $RemovedCerts 条 WDRLocalTestCert 测试证书记录。"
    }
}

if (@(Get-SuiteDevices).Count -ne 0) {
    Write-Warning 'Some virtual COM devices are still pending removal. (部分虚拟 COM 设备仍在等待删除。)'
    # 变量 $RestartRequired：记录对应条件或生命周期状态。
    $RestartRequired = $true
}

function Test-CurrentBootTestSigning {
    if (-not ('SerialPortHelperUninstaller.CodeIntegrity' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace SerialPortHelperUninstaller
{
    public static class CodeIntegrity
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct Information
        {
            public UInt32 Length;
            public UInt32 Options;
        }

        [DllImport("ntdll.dll")]
        private static extern Int32 NtQuerySystemInformation(
            Int32 informationClass,
            ref Information information,
            UInt32 informationLength,
            IntPtr returnLength);

        public static bool IsTestSigningEnabled()
        {
            Information information = new Information();
            information.Length =
                (UInt32)Marshal.SizeOf(typeof(Information));
            Int32 status = NtQuerySystemInformation(
                103, ref information, information.Length, IntPtr.Zero);
            if (status != 0)
                throw new InvalidOperationException(
                    "NtQuerySystemInformation failed: 0x" +
                    status.ToString("X8"));
            return (information.Options & 0x2u) != 0;
        }
    }
}
'@
    }
    return [SerialPortHelperUninstaller.CodeIntegrity]::IsTestSigningEnabled()
}

$ExitCode = 0
if ($RestartRequired) {
    Write-Warning '请重启 Windows 以完成驱动删除。'
    $ExitCode = 3010
} else {
    Write-Host 'com-tool 驱动套件已成功卸载。'
}

# 自动重装和安装失败回滚也调用此脚本，不能修改启动配置。
if (-not $NonInteractive) {
    $AskRestartForUninstall = $RestartRequired
    try {
        if (Test-CurrentBootTestSigning) {
            Write-Warning 'Windows 当前处于测试签名模式。关闭后，其他依赖测试签名的驱动可能无法加载。'
            $Answer = Read-Host '是否立即重启 Windows 并恢复正常模式？[y/N]'
            if ($Answer -match '^(y|yes)$') {
                & bcdedit.exe /set '{current}' testsigning off
                if ($LASTEXITCODE -ne 0) {
                    throw "BCDEdit 返回错误码 $LASTEXITCODE"
                }
                $ExitCode = 3010
                $AskRestartForUninstall = $false
                Write-Host '已设置关闭测试签名，正在重启 Windows 以恢复正常模式...'
                try {
                    Restart-Computer -ErrorAction Stop
                    exit 3010
                } catch {
                    Write-Warning "自动重启失败，已关闭测试签名，请手动重启 Windows。$($_.Exception.Message)"
                }
            } elseif (-not $RestartRequired) {
                Write-Host '已保留测试签名设置，不重启。'
            } else {
                Write-Host '已保留测试签名设置，但卸载驱动仍需要重启 Windows。'
            }
        }
    } catch {
        Write-Warning "无法确认或关闭测试签名，请检查系统启动配置。$($_.Exception.Message)"
        $ExitCode = 1
    }
    if ($AskRestartForUninstall -and $ExitCode -eq 3010 -and (Read-Host '是否现在重启 Windows？选 N 可稍后手动重启 [y/N]') -match '^(y|yes)$') {
        try {
            Restart-Computer -ErrorAction Stop
            exit 3010
        } catch {
            Write-Warning "自动重启失败，请手动重启 Windows。$($_.Exception.Message)"
        }
    }
}

if ($WaitForExit -and -not $NonInteractive) {
    [void](Read-Host 'Press Enter to close this window. (按 Enter 键关闭此窗口。)')
}
exit $ExitCode
