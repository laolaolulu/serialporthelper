# 脚本职责：执行 installer\install.ps1 对应的驱动构建、安装、卸载或设备维护流程。

[CmdletBinding()]
param(
    [string]$PackageDirectory = '',
    [switch]$RestartPorts,
    [switch]$ForceReinstall,
    [switch]$NonInteractive,
    [switch]$ValidateOnly,
    [switch]$WaitOnError,
    [switch]$ResumeInstall,
    [switch]$WaitForExit
)

# 变量 $ErrorActionPreference：保存当前处理步骤所需的中间值。
$ErrorActionPreference = 'Stop'
# 变量 $ScriptDirectory：保存当前处理步骤所需的中间值。
$ScriptDirectory = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($PackageDirectory)) {
    # 变量 $PackageDirectory：保存当前处理步骤所需的中间值。
    $PackageDirectory = $ScriptDirectory
}

$ToolService = 'com-tool'
$VirtualService = 'com-virtual'
$PortsClassKey =
    'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'

# 函数 Set-ChineseConsoleFont：更新对应配置或运行状态。
function Set-ChineseConsoleFont {
    if ([Console]::IsOutputRedirected) {
        return
    }
    if (-not ('SerialPortHelperInstaller.ConsoleFont' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace SerialPortHelperInstaller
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
    [void][SerialPortHelperInstaller.ConsoleFont]::TrySetChineseFont()
}

# 函数 Wait-ForInstallerExit：等待并确保目标状态已经就绪。
function Wait-ForInstallerExit {
    if ($WaitForExit -and -not $NonInteractive) {
        [void](Read-Host 'Press Enter to close this window. (按 Enter 键关闭此窗口。)')
    }
}

# 函数 Complete-Installer：完成挂起操作并回传状态和结果长度。

# SDK 退出时会删除临时目录，续装仅使用管理员目录中的安装文件。
function Get-SystemDriveEncryptionState {
    $drive = $env:SystemDrive
    if ($drive -notmatch '^[A-Za-z]:$') { return 'Unknown' }
    try {
        $volume = Get-CimInstance -Namespace 'root\CIMV2\Security\MicrosoftVolumeEncryption' `
            -ClassName Win32_EncryptableVolume -Filter "DriveLetter='$drive'" -ErrorAction Stop
        if ($volume) {
            $status = Invoke-CimMethod -InputObject $volume -MethodName GetConversionStatus -ErrorAction Stop
            if ($status.ReturnValue -eq 0) {
                if ($status.ConversionStatus -eq 0) { return 'Decrypted' }
                if ($status.ConversionStatus -in 1,2,3,4,5) { return 'Encrypted' }
            }
        }
    } catch {
        # Some Windows installations only expose the BitLocker cmdlet.
    }
    try {
        $volume = Get-BitLockerVolume -MountPoint $drive -ErrorAction Stop
        if ($volume.VolumeStatus -eq 'FullyDecrypted') { return 'Decrypted' }
        if ($volume.VolumeStatus -in 'FullyEncrypted','EncryptionInProgress','DecryptionInProgress','EncryptionPaused','DecryptionPaused') {
            return 'Encrypted'
        }
    } catch {
        # Never infer a decrypted volume from missing permissions or tools.
    }
    return 'Unknown'
}

function Show-SystemDriveReminder {
    switch (Get-SystemDriveEncryptionState) {
        'Decrypted' { return }
        'Encrypted' { Write-Warning '系统盘已加密或正在加解密。请先确认已备份 BitLocker 恢复密钥，重启时可能需要输入。' }
        default { Write-Warning '无法确认系统盘的 BitLocker 状态。如已启用加密，请先确认已备份恢复密钥。' }
    }
}

function Register-DriverResume {
    $key = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce'
    $name = 'SerialPortHelperResume'
    if ($null -ne (Get-Item -LiteralPath $key -ErrorAction Stop).GetValue($name)) {
        Write-Host '已有待继续的安装，请先重启 Windows。'
        return
    }
    $stage = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) ('SerialPortHelper-' + [guid]::NewGuid().ToString('N'))
    $entry = Join-Path $stage 'install.ps1'
    $shell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $cmd = '"{0}" -NoProfile -ExecutionPolicy Bypass -File "{1}" -ResumeInstall -WaitForExit' -f $shell,$entry
    if ($RestartPorts) { $cmd += ' -RestartPorts' }
    if ($ForceReinstall) { $cmd += ' -ForceReinstall' }
    if ($cmd.Length -gt 260) { throw '续装路径过长，未修改启动项。' }
    New-Item -ItemType Directory -Path $stage -ErrorAction Stop | Out-Null
    $registered = $false
    try {
        foreach ($file in $RequiredFiles + @($CertificatePath)) {
            Copy-Item -LiteralPath $file -Destination $stage
        }
        foreach ($file in 'install.ps1','uninstall.ps1') {
            Copy-Item -LiteralPath (Join-Path $ScriptDirectory $file) -Destination $stage
        }
        New-ItemProperty -LiteralPath $key -Name $name -Value $cmd -PropertyType String | Out-Null
        $registered = $true
        & bcdedit.exe /set '{current}' testsigning on
        if ($LASTEXITCODE -ne 0) {
            throw '无法启用测试签名。请检查 Secure Boot 和 BitLocker 策略。已取消续装，未安装驱动。'
        }
    } catch {
        if ($registered) { Remove-ItemProperty -LiteralPath $key -Name $name }
        Remove-ResumeFiles $stage
        throw
    }
}

function Remove-ResumeFiles([string]$Directory) {
    $root = [Environment]::GetFolderPath('ProgramFiles')
    if ((Split-Path -Parent $Directory) -ne $root -or
        (Split-Path -Leaf $Directory) -notmatch '^SerialPortHelper-[0-9a-f]{32}$' -or
        ((Get-Item -LiteralPath $Directory).Attributes -band [IO.FileAttributes]::ReparsePoint)) { return }
    foreach ($leaf in 'com_tool.inf','com_tool.sys','com_tool.cat','com_virtual.inf','com_virtual.sys','com_virtual.cat',
                     'WDRLocalTestCert.cer','install.ps1','uninstall.ps1') {
        [IO.File]::Delete((Join-Path $Directory $leaf))
    }
    [IO.Directory]::Delete($Directory, $false)
}

function Complete-Installer {
    param([Parameter(Mandatory = $true)][int]$ExitCode)

    if ($ResumeInstall -and $ExitCode -in 0,3010,3011 -and -not $ValidateOnly) {
        try { Remove-ResumeFiles $ScriptDirectory } catch { Write-Warning $_.Exception.Message }
    }
    if ($ExitCode -eq 3010 -and -not $NonInteractive) {
        if ((Read-Host '是否现在重启 Windows？选择 N 可稍后手动重启 [y/N]') -match '^(y|yes)$') {
            Restart-Computer -ErrorAction Stop
            exit 3010
        }
    }
    if ($WaitOnError -and $ExitCode -in 3010,3011) { $WaitForExit = $true }
    Wait-ForInstallerExit
    exit $ExitCode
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
    $SafePackageDirectory = if ($PackageDirectory.EndsWith('\')) { "$PackageDirectory\" } else { $PackageDirectory }
    $Arguments = @(
        '-NoLogo',
        '-NoProfile',
        '-ExecutionPolicy', 'Bypass',
        '-File', "`"$PSCommandPath`"",
        '-PackageDirectory', "`"$SafePackageDirectory`""
    )
    foreach ($Switch in @(
            'RestartPorts', 'ForceReinstall', 'NonInteractive',
            'ValidateOnly', 'WaitOnError', 'ResumeInstall', 'WaitForExit')) {
        if (Get-Variable -Name $Switch -ValueOnly) {
            $Arguments += "-$Switch"
        }
    }

    try {
        # 变量 $Process：保存当前处理步骤所需的中间值。
        $Process = Start-Process -FilePath 'powershell.exe' `
            -Verb RunAs -ArgumentList $Arguments -Wait -PassThru
        exit $Process.ExitCode
    } catch {
        Write-Error "Failed to request administrator privileges: $($_.Exception.Message) (请求管理员权限失败。)"
        Wait-ForInstallerExit
        exit 1
    }
}

# 函数 Test-CurrentBootTestSigning：检查输入或当前状态是否满足约束。
function Test-CurrentBootTestSigning {
    if (-not ('SerialPortHelperInstaller.CodeIntegrity' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace SerialPortHelperInstaller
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
    return [SerialPortHelperInstaller.CodeIntegrity]::IsTestSigningEnabled()
}

# 函数 Get-PortsUpperFilters：查询并返回对应状态或标识值。
function Get-PortsUpperFilters {
    return @((Get-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue).UpperFilters) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}

# 函数 Test-MonitorComplete：检查输入或当前状态是否满足约束。
function Test-MonitorComplete {
    # 变量 $ServiceExists：保存当前处理步骤所需的中间值。
    $ServiceExists = [bool](Get-CimInstance Win32_SystemDriver `
        -Filter "Name='$ToolService'" -ErrorAction SilentlyContinue)
    # 变量 $FilterExists：保存当前处理步骤所需的中间值。
    $FilterExists = Get-PortsUpperFilters |
        Where-Object {
            [string]::Equals(
                $_, $ToolService, [StringComparison]::OrdinalIgnoreCase)
        }
    return $ServiceExists -and [bool]$FilterExists
}

# 函数 Test-VirtualComplete：检查输入或当前状态是否满足约束。
function Test-VirtualComplete {
    param([switch]$AllowPendingRestart)
    # 变量 $BusService：保存对应的系统资源或同步对象句柄。
    $BusService = [bool](Get-CimInstance Win32_SystemDriver `
        -Filter "Name='$ToolService'" -ErrorAction SilentlyContinue)
    $RootDevice = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue |
        Where-Object {
            ($_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
             $_.InstanceId -like 'ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*') -and
            ($_.Status -eq 'OK' -or ($AllowPendingRestart -and $_.ConfigManagerErrorCode -eq 14))
        } |
        Select-Object -First 1
    $PortPackage = Get-WindowsDriver -Online -ErrorAction SilentlyContinue |
        Where-Object {
            [IO.Path]::GetFileName($_.OriginalFileName) -eq
                'com_virtual.inf'
        } |
        Select-Object -First 1
    # The com-virtual service is materialized only when the first child COM
    # device is enumerated, so an empty virtual bus is complete without it.
    return $BusService -and [bool]$RootDevice -and [bool]$PortPackage
}

function Test-AnySuiteState {
    if ((Test-MonitorComplete) -or (Test-VirtualComplete)) {
        return $true
    }
    if (Get-PortsUpperFilters | Where-Object {
            [string]::Equals(
                $_, $ToolService, [StringComparison]::OrdinalIgnoreCase)
        }) {
        return $true
    }
    foreach ($Service in @($ToolService, $VirtualService)) {
        if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service") {
            return $true
        }
    }
    if (Get-WindowsDriver -Online -ErrorAction SilentlyContinue |
        Where-Object {
            [IO.Path]::GetFileName($_.OriginalFileName) -in @('com_tool.inf', 'com_virtual.inf')
        } | Select-Object -First 1) {
        return $true
    }
    return [bool](Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object {
            $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
            $_.InstanceId -like 'ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*' -or
            $_.InstanceId -like 'COMVIRTUAL\PORT*'
        } | Select-Object -First 1)
}

# 函数 Register-ToolFilter：添加并登记指定对象。
function Register-ToolFilter {
    param([Parameter(Mandatory = $true)][string]$InfPath)

    if (-not ('SerialPortHelperInstaller.DriverSetup' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

namespace SerialPortHelperInstaller
{
    public static class DriverSetup
    {
        private const UInt32 DIOCR_INSTALLER = 0x00000001;
        private const UInt32 KEY_READ_WRITE = 0x0002001F;
        private const UInt32 INF_STYLE_WIN4 = 0x00000002;
        private const UInt32 SPINST_REGISTRY = 0x00000004;
        private static readonly IntPtr InvalidHandle = new IntPtr(-1);

        [DllImport("setupapi.dll", EntryPoint = "SetupDiOpenClassRegKey",
            SetLastError = true)]
        private static extern IntPtr SetupDiOpenClassRegKey(
            ref Guid classGuid, UInt32 samDesired, UInt32 flags);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode,
            SetLastError = true)]
        private static extern IntPtr SetupOpenInfFileW(
            string fileName, string infClass, UInt32 infStyle,
            out UInt32 errorLine);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode,
            SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool SetupInstallFromInfSectionW(
            IntPtr owner, IntPtr infHandle, string sectionName, UInt32 flags,
            IntPtr relativeKeyRoot, string sourceRootPath, UInt32 copyFlags,
            IntPtr callback, IntPtr context, IntPtr deviceInfoSet,
            IntPtr deviceInfoData);

        [DllImport("setupapi.dll")]
        private static extern void SetupCloseInfFile(IntPtr infHandle);

        [DllImport("advapi32.dll")]
        private static extern Int32 RegCloseKey(IntPtr key);

        public static void RegisterPortsFilter(string infPath)
        {
            Guid portsClass =
                new Guid("4D36E978-E325-11CE-BFC1-08002BE10318");
            IntPtr classKey = SetupDiOpenClassRegKey(
                ref portsClass, KEY_READ_WRITE, DIOCR_INSTALLER);
            if (classKey == InvalidHandle)
                throw new Win32Exception(Marshal.GetLastWin32Error());

            IntPtr infHandle = InvalidHandle;
            try
            {
                UInt32 errorLine;
                infHandle = SetupOpenInfFileW(
                    infPath, null, INF_STYLE_WIN4, out errorLine);
                if (infHandle == InvalidHandle)
                    throw new Win32Exception(
                        Marshal.GetLastWin32Error(),
                        "SetupOpenInfFile failed at line " + errorLine);
                if (!SetupInstallFromInfSectionW(
                        IntPtr.Zero, infHandle, "ComTool.PortsClassFilter",
                        SPINST_REGISTRY, classKey, null, 0, IntPtr.Zero,
                        IntPtr.Zero, IntPtr.Zero, IntPtr.Zero))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
            }
            finally
            {
                if (infHandle != InvalidHandle)
                    SetupCloseInfFile(infHandle);
                RegCloseKey(classKey);
            }
        }
    }
}
'@
    }

    [SerialPortHelperInstaller.DriverSetup]::RegisterPortsFilter($InfPath)
}

# 函数 Set-KmdfServiceBinding：更新对应配置或运行状态。
function Set-KmdfServiceBinding {
    # 变量 $RuntimePath：保存名称、路径或文本配置值。
    $RuntimePath =
        'HKLM:\SYSTEM\CurrentControlSet\Services\Wdf01000\Parameters'
    # 变量 $Runtime：保存超时或时间边界。
    $Runtime = Get-ItemProperty -Path $RuntimePath -ErrorAction Stop
    if ($null -eq $Runtime.MajorVersion -or
        $null -eq $Runtime.MinorVersion) {
        throw 'The installed KMDF runtime version could not be determined. (无法确定已安装的 KMDF 运行时版本。)'
    }

    # 变量 $BindingPath：保存名称、路径或文本配置值。
    $BindingPath =
        "HKLM:\SYSTEM\CurrentControlSet\Services\$ToolService\Parameters\Wdf"
    New-Item -Path $BindingPath -Force | Out-Null
    New-ItemProperty -Path $BindingPath -Name KmdfLibraryVersion `
        -PropertyType String -Value '1.25' -Force | Out-Null
    New-ItemProperty -Path $BindingPath -Name WdfMajorVersion `
        -PropertyType DWord -Value ([int]$Runtime.MajorVersion) `
        -Force | Out-Null
    New-ItemProperty -Path $BindingPath -Name WdfMinorVersion `
        -PropertyType DWord -Value ([int]$Runtime.MinorVersion) `
        -Force | Out-Null
}

# 函数 Add-VirtualRootDevice：添加并登记指定对象。
function Add-VirtualRootDevice {
    if (-not ('SerialPortHelperInstaller.VirtualSetup' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace SerialPortHelperInstaller
{
    public static class VirtualSetup
    {
        [StructLayout(LayoutKind.Sequential)]
        public struct SP_DEVINFO_DATA
        {
            public UInt32 cbSize;
            public Guid ClassGuid;
            public UInt32 DevInst;
            public UIntPtr Reserved;
        }

        [DllImport("setupapi.dll", SetLastError = true)]
        private static extern IntPtr SetupDiCreateDeviceInfoList(
            ref Guid classGuid, IntPtr parent);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode,
            SetLastError = true)]
        private static extern bool SetupDiCreateDeviceInfo(
            IntPtr set, string name, ref Guid classGuid, string description,
            IntPtr parent, UInt32 flags, ref SP_DEVINFO_DATA data);

        [DllImport("setupapi.dll",
            EntryPoint = "SetupDiSetDeviceRegistryPropertyW",
            ExactSpelling = true, SetLastError = true)]
        private static extern bool SetupDiSetDeviceRegistryProperty(
            IntPtr set, ref SP_DEVINFO_DATA data, UInt32 property,
            IntPtr buffer, UInt32 size);

        [DllImport("setupapi.dll", SetLastError = true)]
        private static extern bool SetupDiCallClassInstaller(
            UInt32 installFunction, IntPtr set, ref SP_DEVINFO_DATA data);

        [DllImport("setupapi.dll")]
        private static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);

        public static bool Create()
        {
            Guid systemClass =
                new Guid("4D36E97D-E325-11CE-BFC1-08002BE10318");
            IntPtr set =
                SetupDiCreateDeviceInfoList(ref systemClass, IntPtr.Zero);
            if (set == new IntPtr(-1))
                ThrowLast("SetupDiCreateDeviceInfoList");
            try
            {
                SP_DEVINFO_DATA data = new SP_DEVINFO_DATA();
                data.cbSize =
                    (UInt32)Marshal.SizeOf(typeof(SP_DEVINFO_DATA));
                if (!SetupDiCreateDeviceInfo(
                        set, "COMVIRTUAL_BUS",
                        ref systemClass,
                        "com-tool virtual serial bus", IntPtr.Zero,
                        1, ref data))
                    ThrowLast("SetupDiCreateDeviceInfo");
                byte[] hardwareId =
                    System.Text.Encoding.Unicode.GetBytes(
                        "ROOT\\COMVIRTUAL_BUS\0\0");
                GCHandle hardwareIdHandle =
                    GCHandle.Alloc(hardwareId, GCHandleType.Pinned);
                try
                {
                    if (!SetupDiSetDeviceRegistryProperty(
                            set, ref data, 1,
                            hardwareIdHandle.AddrOfPinnedObject(),
                            (UInt32)hardwareId.Length))
                        ThrowLast("SetupDiSetDeviceRegistryProperty");
                }
                finally
                {
                    hardwareIdHandle.Free();
                }
                if (!SetupDiCallClassInstaller(0x19, set, ref data))
                    ThrowLast("SetupDiCallClassInstaller(DIF_REGISTERDEVICE)");
            }
            finally
            {
                SetupDiDestroyDeviceInfoList(set);
            }

            // com_tool.inf is staged before this method runs. Registering the
            // root devnode is therefore sufficient for PnP to select and bind
            // the matching package; a second UpdateDriver call races devnode
            // publication on some Windows builds.
            return false;
        }

        private static void ThrowLast(string operation)
        {
            Int32 error = Marshal.GetLastWin32Error();
            throw new System.ComponentModel.Win32Exception(
                error, operation + " failed");
        }
    }
}
'@
    }

    return [SerialPortHelperInstaller.VirtualSetup]::Create()
}

function Update-MonitorPorts {
    try {
        $ports = @(Get-PnpDevice -Class Ports -PresentOnly -ErrorAction Stop)
    } catch {
        if ($_.FullyQualifiedErrorId -like 'CmdletizationQuery_NotFound*') { return $false }
        Write-Warning "无法枚举串口，未验证监控驱动是否已挂载。$($_.Exception.Message)"
        return $false
    }
    $pending = $false
    foreach ($port in $ports) {
        $id = $port.InstanceId
        if (-not $id) { continue }
        # CM_PROB_NEED_RESTART. Ignore disabled and otherwise inactive devices.
        if ($port.ConfigManagerErrorCode -eq 14) { $pending = $true; continue }
        if ($port.Status -ne 'OK') { continue }
        try {
            if (-not $RestartPorts) {
                $stack = (Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_Stack -ErrorAction Stop).Data
                if (-not $stack) { throw '未获取到设备驱动栈。' }
                if ($stack -contains "\Driver\$ToolService") { continue }
            }
            # Ask PnP for a normal restart. Never force a vetoed device to stop.
            Write-Host "正在刷新端口 $id ($($port.FriendlyName))"
            $output = & pnputil.exe /restart-device $id 2>&1
            $code = $LASTEXITCODE
            $output | ForEach-Object { Write-Host $_ }
            if ($code -eq 3010 -or ($output -join ' ') -match 'system reboot is needed|pending system reboot|需要重新启动系统|需要重启系统') {
                $pending = $true
                continue
            }
            $current = Get-PnpDevice -InstanceId $id -PresentOnly -ErrorAction Stop
            if ($current.ConfigManagerErrorCode -eq 14) { $pending = $true; continue }
            if ($code -ne 0) { throw "PnPUtil 返回 $code。" }
            $stack = (Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_Stack -ErrorAction Stop).Data
            if ($stack -notcontains "\Driver\$ToolService") { throw '监控驱动尚未挂载。' }
        } catch {
            Write-Warning "端口 $id 刷新未确认。$($_.Exception.Message) 请关闭占用串口的程序后重新运行安装脚本，或重新插拔设备。"
        }
    }
    return $pending
}

function Complete-DriverInstallation {
    param([bool]$Pending)
    if (-not $Pending) { $Pending = Update-MonitorPorts }
    if ($Pending) {
        Write-Warning 'Windows 要求重启以完成驱动或端口设备更新。'
        Complete-Installer -ExitCode 3010
    }
    Complete-Installer -ExitCode 0
}

# 函数 Invoke-FullUninstall：封装对应处理步骤，并集中管理其状态与错误边界。
function Invoke-FullUninstall {
    # 变量 $Arguments：保存当前处理步骤所需的中间值。
    $Arguments = @(
        '-NoLogo', '-NoProfile', '-NonInteractive',
        '-ExecutionPolicy', 'Bypass',
        '-File', (Join-Path $ScriptDirectory 'uninstall.ps1'),
        '-RestartPorts', '-NonInteractive'
    )
    & powershell.exe @Arguments | ForEach-Object { Write-Host $_ }
    return $LASTEXITCODE
}

trap {
    if ($WaitOnError) { $WaitForExit = $true }
    # 变量 $ErrorActionPreference：保存当前处理步骤所需的中间值。
    $ErrorActionPreference = 'Continue'
    Write-Host "Installation failed: $($_.Exception.Message) (安装失败。)" `
        -ForegroundColor Red
    Wait-ForInstallerExit
    exit 1
}

Set-ChineseConsoleFont
# 变量 $PackageDirectory：保存当前处理步骤所需的中间值。
$PackageDirectory = (Resolve-Path $PackageDirectory).Path
# 变量 $CertificatePath：保存名称、路径或文本配置值。
$CertificatePath = Join-Path $PackageDirectory 'WDRLocalTestCert.cer'
# 变量 $ToolInf：保存当前处理步骤所需的中间值。
$ToolInf = Join-Path $PackageDirectory 'com_tool.inf'
# 变量 $VirtualInf：保存当前处理步骤所需的中间值。
$VirtualInf = Join-Path $PackageDirectory 'com_virtual.inf'
# 变量 $Catalogs：保存当前处理步骤所需的中间值。
$Catalogs = @(
    (Join-Path $PackageDirectory 'com_tool.cat'),
    (Join-Path $PackageDirectory 'com_virtual.cat')
)
# 变量 $RequiredFiles：保存当前处理步骤所需的中间值。
$RequiredFiles = @(
    $ToolInf,
    (Join-Path $PackageDirectory 'com_tool.sys'),
    $VirtualInf,
    (Join-Path $PackageDirectory 'com_virtual.sys')
) + $Catalogs
foreach ($Path in $RequiredFiles) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Unified driver package file is missing: $Path (统一驱动包文件缺失。)"
    }
}

# 变量 $Signatures：保存当前处理步骤所需的中间值。
$Signatures = @($Catalogs | ForEach-Object {
        Get-AuthenticodeSignature -LiteralPath $_
    })
if ($Signatures.Count -ne 2 -or
    ($Signatures | Where-Object { -not $_.SignerCertificate })) {
    throw 'Every driver catalog must have an Authenticode signer. (每个驱动目录文件都必须具有 Authenticode 签名。)'
}
# A trusted local test certificate can also report Valid.
$Production = @($Signatures | Where-Object {
    $_.Status -eq 'Valid' -and
    $_.SignerCertificate.Subject -match '(?:^|,\s*)O=Microsoft Corporation(?:,|$)' -and
    $_.SignerCertificate.Subject -match '^CN=Microsoft Windows Hardware Compatibility Publisher(?:,|$)'
})
$TestPackage = $Production.Count -ne $Catalogs.Count
if ($TestPackage) {
    if ($Production.Count -or -not (Test-Path -LiteralPath $CertificatePath -PathType Leaf)) {
        throw '无法确认正式签名或测试证书缺失。请使用同一版本的完整驱动包。'
    }
    $Certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new($CertificatePath)
    foreach ($Signature in $Signatures) {
        if ($Signature.SignerCertificate.Thumbprint -ne $Certificate.Thumbprint -or
            $Certificate.Subject -ne 'CN=WDRLocalTestCert' -or
            $Signature.Status -notin @('Valid','NotTrusted','UnknownError')) {
            throw '驱动签名异常或与测试证书不匹配，已停止安装。'
        }
    }
    Write-Host '检测到测试签名驱动。'
} else {
    Write-Host '检测到 Microsoft 正式签名驱动，无需测试模式。'
}
if ($ValidateOnly) {
    Write-Host (
        'Unified package validation succeeded. Catalog signature status: ' +
        (($Signatures.Status | Sort-Object -Unique) -join ', ') +
        ' (统一驱动包验证成功。)')
    Complete-Installer -ExitCode 0
}

if (-not (Test-Administrator)) {
    Invoke-ElevatedSelf
}

if (-not $ForceReinstall -and -not $ResumeInstall -and -not $NonInteractive -and (Test-AnySuiteState)) {
    $InstalledComplete = (Test-MonitorComplete) -and (Test-VirtualComplete)
    $InstalledPending = (-not $InstalledComplete) -and (Test-MonitorComplete) -and (Test-VirtualComplete -AllowPendingRestart)
    if ($InstalledComplete) {
        Write-Host '检测到本机已安装 laolaolulu.serialport 驱动套件。'
    } elseif ($InstalledPending) {
        Write-Warning '检测到本机已安装 laolaolulu.serialport 驱动套件（等待重启生效）。'
    } else {
        Write-Warning '检测到本机存在不完整的 laolaolulu.serialport 驱动安装状态。'
    }
    if ((Read-Host '是否卸载并重新安装驱动？[y/N]') -match '^(y|yes)$') {
        $ForceReinstall = $true
    } elseif ($InstalledComplete) {
        Write-Host '保留现有驱动安装，已取消重新安装。'
        Complete-Installer -ExitCode 0
    } elseif ($InstalledPending) {
        Write-Warning '驱动套件仍在等待重启生效，请先重启 Windows。'
        Complete-Installer -ExitCode 3010
    } else {
        Write-Host '已取消安装。'
        Complete-Installer -ExitCode 1223
    }
}

if ($TestPackage -and -not (Test-CurrentBootTestSigning)) {
    Write-Warning '当前驱动为测试签名，Windows 本次启动未进入测试签名模式。尚未安装驱动。'
    if ($NonInteractive) { Complete-Installer -ExitCode 3011 }
    if ($ResumeInstall) {
        Write-Warning '重启后仍未进入测试模式。请检查启动项、Secure Boot 和 BitLocker 策略后重新运行安装程序。不会再次自动重启。'
        Complete-Installer -ExitCode 3011
    }

    Write-Host '启用测试签名会放宽系统驱动签名限制，仅建议用于测试设备。请先保存工作。'
    Show-SystemDriveReminder
    Write-Host '同意后将暂存安装包，下次重启并使用管理员账户登录时自动继续安装，可能需要确认管理员授权。'
    if ((Read-Host '是否启用测试签名并安排重启后继续安装？[y/N]') -notmatch '^(y|yes)$') {
        Complete-Installer -ExitCode 1223
    }

    Register-DriverResume
    Write-Host '设置已保存。请重启 Windows，登录管理员账户并按提示完成安装。若窗口未出现，请重新运行 install.cmd 或再次启动 SDK 安装。'
    if ((Read-Host '是否现在重启 Windows？选择 N 可稍后手动重启 [y/N]') -match '^(y|yes)$') {
        Restart-Computer -ErrorAction Stop
        exit 3010
    }
    exit 3010
}

$SuiteComplete = (Test-MonitorComplete) -and (Test-VirtualComplete)
if ($SuiteComplete -and -not $ForceReinstall) {
    Write-Host 'The complete com-tool driver suite is already installed. (完整的 com-tool 驱动套件已经安装。)'
    Complete-DriverInstallation -Pending $false
}
if (-not $ForceReinstall -and (Test-MonitorComplete) -and (Test-VirtualComplete -AllowPendingRestart)) {
    Write-Warning '驱动套件已安装但仍在等待重启生效，请先重启 Windows。'
    Complete-Installer -ExitCode 3010
}

Write-Host 'Installing the laolaolulu.serialport driver suite... (正在安装 laolaolulu.serialport 驱动套件...)'
if ($TestPackage) {
    foreach ($Store in @(
            'Cert:\LocalMachine\Root',
            'Cert:\LocalMachine\TrustedPublisher')) {
        if (-not (Get-ChildItem $Store |
                Where-Object Thumbprint -eq $Certificate.Thumbprint)) {
            Import-Certificate -FilePath $CertificatePath `
                -CertStoreLocation $Store | Out-Null
        }
    }
    # 变量 $Signatures：保存当前处理步骤所需的中间值。
    $Signatures = @($Catalogs | ForEach-Object {
            Get-AuthenticodeSignature -LiteralPath $_
        })
    if ($Signatures | Where-Object Status -ne 'Valid') {
        throw 'Catalog signature validation failed after trusting WDRLocalTestCert.cer. (信任 WDRLocalTestCert.cer 后，驱动目录签名验证仍然失败。)'
    }
}

if ((Test-AnySuiteState) -or $ForceReinstall) {
    Write-Warning 'Removing the existing driver suite before reinstallation. (重新安装前正在删除现有驱动套件。)'
    # 变量 $UninstallExit：保存当前处理步骤所需的中间值。
    $UninstallExit = Invoke-FullUninstall
    if ($UninstallExit -ne 0) {
        if ($UninstallExit -eq 3010) {
            Write-Warning 'A restart is required before the driver suite can be reinstalled. (重新安装驱动套件前必须重启 Windows。)'
            Complete-Installer -ExitCode 3010
        }
        throw "Existing driver suite removal failed with exit code $UninstallExit. (删除现有驱动套件失败。)"
    }
}

# 变量 $RebootRequired：记录对应条件或生命周期状态。
$RebootRequired = $false
try {
    Write-Host 'Staging the com-virtual port package... (正在暂存 com-virtual 端口驱动包...)'
    & pnputil.exe /add-driver $VirtualInf
    if ($LASTEXITCODE -eq 3010) { $RebootRequired = $true }
    elseif ($LASTEXITCODE -ne 0) {
        throw "Could not stage com_virtual.inf (exit $LASTEXITCODE). (无法暂存 com_virtual.inf。)"
    }

    Write-Host 'Staging the com-tool bus package... (正在暂存 com-tool 总线驱动包...)'
    & pnputil.exe /add-driver $ToolInf
    if ($LASTEXITCODE -eq 3010) { $RebootRequired = $true }
    elseif ($LASTEXITCODE -ne 0) {
        throw "Could not stage com_tool.inf (exit $LASTEXITCODE). (无法暂存 com_tool.inf。)"
    }

    Write-Host 'Installing com-tool and creating ROOT\COMVIRTUAL_BUS... (正在安装 com-tool 并创建虚拟串口根总线...)'
    if (Add-VirtualRootDevice) {
        # 变量 $RebootRequired：记录对应条件或生命周期状态。
        $RebootRequired = $true
    }
    & pnputil.exe /add-driver $ToolInf /install
    if ($LASTEXITCODE -eq 3010) { $RebootRequired = $true }
    elseif ($LASTEXITCODE -ne 0) {
        throw "Could not bind com_tool.inf to the root device (exit $LASTEXITCODE). (无法将 com_tool.inf 绑定到根设备。)"
    }
    Set-KmdfServiceBinding
    Register-ToolFilter -InfPath $ToolInf
    if (-not (Test-MonitorComplete)) {
        throw 'com-tool installation did not produce a complete service/filter state. (com-tool 安装后未形成完整的服务和筛选器状态。)'
    }
    if (-not (Test-VirtualComplete)) {
        if (Test-VirtualComplete -AllowPendingRestart) {
            $RebootRequired = $true
        } else {
            throw 'com-tool virtual bus installation did not produce a complete device/service state. (com-tool 虚拟总线安装后未形成完整的设备和服务状态。)'
        }
    }
}
catch {
    # 变量 $OriginalError：保存操作返回的状态码或结果。
    $OriginalError = $_
    Write-Warning (
        'Installation failed before rollback: ' +
        $OriginalError.Exception.Message +
        ' (安装在回滚前失败。)')
    Write-Warning 'Installation failed. Removing the entire driver suite... (安装失败，正在删除整个驱动套件...)'
    # 变量 $RollbackExit：保存当前处理步骤所需的中间值。
    $RollbackExit = Invoke-FullUninstall
    # 变量 $RollbackText：保存名称、路径或文本配置值。
    $RollbackText = if ($RollbackExit -eq 0) {
        'Full rollback completed.'
    } elseif ($RollbackExit -eq 3010) {
        'Rollback requires a Windows restart.'
    } else {
        "Rollback also failed with exit code $RollbackExit."
    }
    throw "$($OriginalError.Exception.Message) $RollbackText (安装回滚处理结束。)"
}

if (-not $RebootRequired) { Write-Host '驱动套件安装完成。' }
Complete-DriverInstallation -Pending $RebootRequired
