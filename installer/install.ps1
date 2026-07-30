[CmdletBinding()]
param(
    [string]$PackageDirectory = '',
    [switch]$RestartPorts,
    [switch]$ForceReinstall,
    [switch]$NonInteractive,
    [switch]$ValidateOnly,
    [switch]$WaitForExit
)

$ErrorActionPreference = 'Stop'
$ScriptDirectory = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($PackageDirectory)) {
    $PackageDirectory = $ScriptDirectory
}

$ToolService = 'com-tool'
$VirtualService = 'com-virtual'
$LegacyMonitorService = 'com-monitor'
$LegacyVirtualPortService = 'com-virtual-port'
$PortsClassKey =
    'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'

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

function Wait-ForInstallerExit {
    if ($WaitForExit -and -not $NonInteractive) {
        [void](Read-Host 'Press Enter to close this window. (按 Enter 键关闭此窗口。)')
    }
}

function Complete-Installer {
    param([Parameter(Mandatory = $true)][int]$ExitCode)

    Wait-ForInstallerExit
    exit $ExitCode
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
        '-File', "`"$PSCommandPath`"",
        '-PackageDirectory', "`"$PackageDirectory`""
    )
    foreach ($Switch in @(
            'RestartPorts', 'ForceReinstall', 'NonInteractive',
            'ValidateOnly', 'WaitForExit')) {
        if (Get-Variable -Name $Switch -ValueOnly) {
            $Arguments += "-$Switch"
        }
    }

    try {
        $Process = Start-Process -FilePath 'powershell.exe' `
            -Verb RunAs -ArgumentList $Arguments -Wait -PassThru
        exit $Process.ExitCode
    } catch {
        Write-Error "Failed to request administrator privileges: $($_.Exception.Message) (请求管理员权限失败。)"
        Wait-ForInstallerExit
        exit 1
    }
}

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

function Get-PortsUpperFilters {
    return @((Get-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue).UpperFilters) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}

function Test-MonitorComplete {
    $ServiceExists = [bool](Get-CimInstance Win32_SystemDriver `
        -Filter "Name='$ToolService'" -ErrorAction SilentlyContinue)
    $FilterExists = Get-PortsUpperFilters |
        Where-Object {
            [string]::Equals(
                $_, $ToolService, [StringComparison]::OrdinalIgnoreCase)
        }
    return $ServiceExists -and [bool]$FilterExists
}

function Test-VirtualComplete {
    $BusService = [bool](Get-CimInstance Win32_SystemDriver `
        -Filter "Name='$ToolService'" -ErrorAction SilentlyContinue)
    $RootDevice = Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object {
            ($_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
             $_.InstanceId -like 'ROOT\DEVGEN\COMVIRTUAL_BUS*' -or
             $_.InstanceId -like 'ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*') -and
            $_.Status -eq 'OK'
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
    foreach ($Service in @(
            $ToolService, $VirtualService,
            $LegacyMonitorService, $LegacyVirtualPortService)) {
        if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service") {
            return $true
        }
    }
    if (Get-WindowsDriver -Online -ErrorAction SilentlyContinue |
        Where-Object {
            [IO.Path]::GetFileName($_.OriginalFileName) -in @(
                'com_tool.inf', 'com_virtual.inf',
                'com_monitor.inf', 'com_virtual_bus.inf',
                'com_virtual_port.inf')
        } | Select-Object -First 1) {
        return $true
    }
    return [bool](Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object {
            $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
            $_.InstanceId -like 'ROOT\DEVGEN\COMVIRTUAL_BUS*' -or
            $_.InstanceId -like 'ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*' -or
            $_.InstanceId -like 'COMVIRTUAL\PORT*'
        } | Select-Object -First 1)
}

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

function Set-KmdfServiceBinding {
    $RuntimePath =
        'HKLM:\SYSTEM\CurrentControlSet\Services\Wdf01000\Parameters'
    $Runtime = Get-ItemProperty -Path $RuntimePath -ErrorAction Stop
    if ($null -eq $Runtime.MajorVersion -or
        $null -eq $Runtime.MinorVersion) {
        throw 'The installed KMDF runtime version could not be determined. (无法确定已安装的 KMDF 运行时版本。)'
    }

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
                        set, "com-tool virtual serial bus",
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

function Invoke-FullUninstall {
    $Arguments = @(
        '-NoLogo', '-NoProfile', '-NonInteractive',
        '-ExecutionPolicy', 'Bypass',
        '-File', (Join-Path $ScriptDirectory 'uninstall.ps1'),
        '-RestartPorts', '-NonInteractive'
    )
    & powershell.exe @Arguments
    return $LASTEXITCODE
}

trap {
    $ErrorActionPreference = 'Continue'
    Write-Host "Installation failed: $($_.Exception.Message) (安装失败。)" `
        -ForegroundColor Red
    Wait-ForInstallerExit
    exit 1
}

Set-ChineseConsoleFont
$PackageDirectory = (Resolve-Path $PackageDirectory).Path
$CertificatePath = Join-Path $PackageDirectory 'WDRLocalTestCert.cer'
$ToolInf = Join-Path $PackageDirectory 'com_tool.inf'
$VirtualInf = Join-Path $PackageDirectory 'com_virtual.inf'
$Catalogs = @(
    (Join-Path $PackageDirectory 'com_tool.cat'),
    (Join-Path $PackageDirectory 'com_virtual.cat')
)
$RequiredFiles = @(
    $ToolInf,
    (Join-Path $PackageDirectory 'com_tool.sys'),
    $VirtualInf,
    (Join-Path $PackageDirectory 'com_virtual.sys'),
    $CertificatePath
) + $Catalogs
foreach ($Path in $RequiredFiles) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Unified driver package file is missing: $Path (统一驱动包文件缺失。)"
    }
}

$Signatures = @($Catalogs | ForEach-Object {
        Get-AuthenticodeSignature -LiteralPath $_
    })
if ($Signatures.Count -ne 2 -or
    ($Signatures | Where-Object { -not $_.SignerCertificate })) {
    throw 'Every driver catalog must have an Authenticode signer. (每个驱动目录文件都必须具有 Authenticode 签名。)'
}
$SignerThumbprints =
    @($Signatures.SignerCertificate.Thumbprint | Sort-Object -Unique)
if ($SignerThumbprints.Count -ne 1) {
    throw 'All driver catalogs must be signed by the same certificate. (所有驱动目录文件必须由同一个证书签名。)'
}
$Certificate =
    [Security.Cryptography.X509Certificates.X509Certificate2]::new(
        $CertificatePath)
if ($Certificate.Thumbprint -ne $SignerThumbprints[0]) {
    throw 'WDRLocalTestCert.cer does not match the catalog signer. (WDRLocalTestCert.cer 与驱动目录签名者不匹配。)'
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

Write-Host 'Installing the laolaolulu.serialport driver suite... (正在安装 laolaolulu.serialport 驱动套件...)'
if ($Signatures | Where-Object Status -ne 'Valid') {
    foreach ($Store in @(
            'Cert:\LocalMachine\Root',
            'Cert:\LocalMachine\TrustedPublisher')) {
        if (-not (Get-ChildItem $Store |
                Where-Object Thumbprint -eq $Certificate.Thumbprint)) {
            Import-Certificate -FilePath $CertificatePath `
                -CertStoreLocation $Store | Out-Null
        }
    }
    $Signatures = @($Catalogs | ForEach-Object {
            Get-AuthenticodeSignature -LiteralPath $_
        })
    if ($Signatures | Where-Object Status -ne 'Valid') {
        throw 'Catalog signature validation failed after trusting WDRLocalTestCert.cer. (信任 WDRLocalTestCert.cer 后，驱动目录签名验证仍然失败。)'
    }
}

$SuiteComplete = (Test-MonitorComplete) -and (Test-VirtualComplete)
if ($SuiteComplete -and -not $ForceReinstall) {
    Write-Host 'The complete com-tool driver suite is already installed. (完整的 com-tool 驱动套件已经安装。)'
    Complete-Installer -ExitCode 0
}

if (-not (Test-CurrentBootTestSigning)) {
    if ($NonInteractive) {
        throw 'TEST_SIGNING_REQUIRED: Windows is not booted in Test Signing mode. (Windows 当前未以测试签名模式启动。)'
    }
    Write-Warning 'Windows is not currently booted in Test Signing mode. (Windows 当前未以测试签名模式启动。)'
    $Answer = Read-Host 'Enable Test Signing and restart Windows now? [y/N] (是否启用测试签名并立即重启 Windows？[y/N])'
    if ($Answer -notmatch '^(?i:y|yes)$') {
        throw 'Installation cancelled because Test Signing is disabled. (测试签名已禁用，安装已取消。)'
    }
    & bcdedit.exe /set testsigning on
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not enable Test Signing. Check Secure Boot and BitLocker policy. (无法启用测试签名，请检查安全启动和 BitLocker 策略。)'
    }
    Restart-Computer -Force
    Complete-Installer -ExitCode 3010
}

if ((Test-AnySuiteState) -or $ForceReinstall) {
    Write-Warning 'Removing the existing driver suite before reinstallation. (重新安装前正在删除现有驱动套件。)'
    $UninstallExit = Invoke-FullUninstall
    if ($UninstallExit -ne 0) {
        if ($UninstallExit -eq 3010) {
            Write-Warning 'A restart is required before the driver suite can be reinstalled. (重新安装驱动套件前必须重启 Windows。)'
            Complete-Installer -ExitCode 3010
        }
        throw "Existing driver suite removal failed with exit code $UninstallExit. (删除现有驱动套件失败。)"
    }
}

$RebootRequired = $false
try {
    Write-Host 'Staging the com-virtual port package... (正在暂存 com-virtual 端口驱动包...)'
    & pnputil.exe /add-driver $VirtualInf
    if ($LASTEXITCODE -ne 0) {
        throw "Could not stage com_virtual.inf (exit $LASTEXITCODE). (无法暂存 com_virtual.inf。)"
    }

    Write-Host 'Staging the com-tool bus package... (正在暂存 com-tool 总线驱动包...)'
    & pnputil.exe /add-driver $ToolInf
    if ($LASTEXITCODE -ne 0) {
        throw "Could not stage com_tool.inf (exit $LASTEXITCODE). (无法暂存 com_tool.inf。)"
    }

    Write-Host 'Installing com-tool and creating ROOT\COMVIRTUAL_BUS... (正在安装 com-tool 并创建虚拟串口根总线...)'
    if (Add-VirtualRootDevice) {
        $RebootRequired = $true
    }
    & pnputil.exe /add-driver $ToolInf /install
    if ($LASTEXITCODE -ne 0) {
        throw "Could not bind com_tool.inf to the root device (exit $LASTEXITCODE). (无法将 com_tool.inf 绑定到根设备。)"
    }
    Set-KmdfServiceBinding
    Register-ToolFilter -InfPath $ToolInf
    if (-not (Test-MonitorComplete)) {
        throw 'com-tool installation did not produce a complete service/filter state. (com-tool 安装后未形成完整的服务和筛选器状态。)'
    }
    if (-not (Test-VirtualComplete)) {
        throw 'com-tool virtual bus installation did not produce a complete device/service state. (com-tool 虚拟总线安装后未形成完整的设备和服务状态。)'
    }
}
catch {
    $OriginalError = $_
    Write-Warning (
        'Installation failed before rollback: ' +
        $OriginalError.Exception.Message +
        ' (安装在回滚前失败。)')
    Write-Warning 'Installation failed. Removing the entire driver suite... (安装失败，正在删除整个驱动套件...)'
    $RollbackExit = Invoke-FullUninstall
    $RollbackText = if ($RollbackExit -eq 0) {
        'Full rollback completed.'
    } elseif ($RollbackExit -eq 3010) {
        'Rollback requires a Windows restart.'
    } else {
        "Rollback also failed with exit code $RollbackExit."
    }
    throw "$($OriginalError.Exception.Message) $RollbackText (安装回滚处理结束。)"
}

if ($RestartPorts) {
    Write-Warning 'Restarting all Ports-class devices; serial connections will be interrupted. (正在重启所有端口类设备，串口连接将暂时中断。)'
    & (Join-Path $ScriptDirectory 'restart-ports.ps1')
} else {
    $RebootRequired = $true
}

Write-Host 'com-tool driver suite installation completed. (com-tool 驱动套件安装完成。)'
if ($RebootRequired) {
    Write-Warning 'Restart Windows to finish attaching the monitor to existing serial ports. (请重启 Windows，以完成监控驱动与现有串口的连接。)'
    Complete-Installer -ExitCode 3010
}
Complete-Installer -ExitCode 0
