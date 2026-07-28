[CmdletBinding()]
param(
    [string]$PackageDirectory = '',
    [switch]$RestartPorts,
    [switch]$ForceReinstall,
    [switch]$NonInteractive,
    [switch]$ValidateOnly
)

$ErrorActionPreference = 'Stop'
$ScriptDirectory = Split-Path -Parent $MyInvocation.MyCommand.Path
if ([string]::IsNullOrWhiteSpace($PackageDirectory)) {
    $PackageDirectory = $ScriptDirectory
}

$MonitorService = 'com-monitor'
$VirtualBusService = 'com-virtual'
$VirtualPortService = 'com-virtual-port'
$PortsClassKey =
    'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'

function Assert-Administrator {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    if (-not $Principal.IsInRole(
            [Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run this installer from an elevated PowerShell window.'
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
    $ServiceExists =
        Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$MonitorService"
    $FilterExists = Get-PortsUpperFilters |
        Where-Object {
            [string]::Equals(
                $_, $MonitorService, [StringComparison]::OrdinalIgnoreCase)
        }
    return $ServiceExists -and [bool]$FilterExists
}

function Test-VirtualComplete {
    $BusService =
        Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$VirtualBusService"
    $RootDevice = Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object { $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' } |
        Select-Object -First 1
    $PortPackage = Get-WindowsDriver -Online -ErrorAction SilentlyContinue |
        Where-Object {
            [IO.Path]::GetFileName($_.OriginalFileName) -eq
                'com_virtual_port.inf'
        } |
        Select-Object -First 1
    return $BusService -and [bool]$RootDevice -and [bool]$PortPackage
}

function Test-AnySuiteState {
    if ((Test-MonitorComplete) -or (Test-VirtualComplete)) {
        return $true
    }
    if (Get-PortsUpperFilters | Where-Object {
            [string]::Equals(
                $_, $MonitorService, [StringComparison]::OrdinalIgnoreCase)
        }) {
        return $true
    }
    foreach ($Service in @(
            $MonitorService, $VirtualBusService, $VirtualPortService)) {
        if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service") {
            return $true
        }
    }
    if (Get-WindowsDriver -Online -ErrorAction SilentlyContinue |
        Where-Object {
            [IO.Path]::GetFileName($_.OriginalFileName) -in @(
                'com_virtual_bus.inf', 'com_virtual_port.inf')
        } | Select-Object -First 1) {
        return $true
    }
    return [bool](Get-PnpDevice -ErrorAction SilentlyContinue |
        Where-Object {
            $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
            $_.InstanceId -like 'COMVIRTUAL\PORT*'
        } | Select-Object -First 1)
}

function Install-MonitorPackage {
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
        private const UInt32 DIIRFLAG_FORCE_INF = 0x00000002;
        private const UInt32 DIOCR_INSTALLER = 0x00000001;
        private const UInt32 KEY_READ_WRITE = 0x0002001F;
        private const UInt32 INF_STYLE_WIN4 = 0x00000002;
        private const UInt32 SPINST_REGISTRY = 0x00000004;
        private static readonly IntPtr InvalidHandle = new IntPtr(-1);

        [DllImport("newdev.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool DiInstallDriverW(
            IntPtr parentWindow, string infPath, UInt32 flags,
            [MarshalAs(UnmanagedType.Bool)] out bool needReboot);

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

        public static bool InstallMonitor(string infPath)
        {
            bool needReboot;
            if (!DiInstallDriverW(
                    IntPtr.Zero, infPath, DIIRFLAG_FORCE_INF, out needReboot))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            return needReboot;
        }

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
                        IntPtr.Zero, infHandle, "ComMonitor.PortsClassFilter",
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

    $NeedReboot =
        [SerialPortHelperInstaller.DriverSetup]::InstallMonitor($InfPath)
    [SerialPortHelperInstaller.DriverSetup]::RegisterPortsFilter($InfPath)
    return $NeedReboot
}

function Set-KmdfServiceBinding {
    $RuntimePath =
        'HKLM:\SYSTEM\CurrentControlSet\Services\Wdf01000\Parameters'
    $Runtime = Get-ItemProperty -Path $RuntimePath -ErrorAction Stop
    if ($null -eq $Runtime.MajorVersion -or
        $null -eq $Runtime.MinorVersion) {
        throw 'The installed KMDF runtime version could not be determined.'
    }

    $BindingPath =
        "HKLM:\SYSTEM\CurrentControlSet\Services\$MonitorService\Parameters\Wdf"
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
    param([Parameter(Mandatory = $true)][string]$InfPath)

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

        [DllImport("setupapi.dll", SetLastError = true)]
        private static extern bool SetupDiSetDeviceRegistryProperty(
            IntPtr set, ref SP_DEVINFO_DATA data, UInt32 property,
            byte[] buffer, UInt32 size);

        [DllImport("setupapi.dll", SetLastError = true)]
        private static extern bool SetupDiCallClassInstaller(
            UInt32 installFunction, IntPtr set, ref SP_DEVINFO_DATA data);

        [DllImport("setupapi.dll")]
        private static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);

        [DllImport("newdev.dll", CharSet = CharSet.Unicode,
            SetLastError = true)]
        private static extern bool UpdateDriverForPlugAndPlayDevices(
            IntPtr parent, string hardwareId, string infPath,
            UInt32 flags, out bool rebootRequired);

        public static bool Create(string infPath)
        {
            Guid systemClass =
                new Guid("4D36E97D-E325-11CE-BFC1-08002BE10318");
            IntPtr set =
                SetupDiCreateDeviceInfoList(ref systemClass, IntPtr.Zero);
            if (set == new IntPtr(-1))
                Marshal.ThrowExceptionForHR(
                    Marshal.GetHRForLastWin32Error());
            try
            {
                SP_DEVINFO_DATA data = new SP_DEVINFO_DATA();
                data.cbSize =
                    (UInt32)Marshal.SizeOf(typeof(SP_DEVINFO_DATA));
                if (!SetupDiCreateDeviceInfo(
                        set, "com-virtual virtual serial bus",
                        ref systemClass,
                        "com-virtual virtual serial bus", IntPtr.Zero,
                        1, ref data))
                    Marshal.ThrowExceptionForHR(
                        Marshal.GetHRForLastWin32Error());
                byte[] hardwareId =
                    System.Text.Encoding.Unicode.GetBytes(
                        "ROOT\\COMVIRTUAL_BUS\0\0");
                if (!SetupDiSetDeviceRegistryProperty(
                        set, ref data, 1, hardwareId,
                        (UInt32)hardwareId.Length))
                    Marshal.ThrowExceptionForHR(
                        Marshal.GetHRForLastWin32Error());
                if (!SetupDiCallClassInstaller(0x19, set, ref data))
                    Marshal.ThrowExceptionForHR(
                        Marshal.GetHRForLastWin32Error());
            }
            finally
            {
                SetupDiDestroyDeviceInfoList(set);
            }

            bool rebootRequired;
            if (!UpdateDriverForPlugAndPlayDevices(
                    IntPtr.Zero, "ROOT\\COMVIRTUAL_BUS", infPath, 1,
                    out rebootRequired))
                Marshal.ThrowExceptionForHR(
                    Marshal.GetHRForLastWin32Error());
            return rebootRequired;
        }
    }
}
'@
    }

    return [SerialPortHelperInstaller.VirtualSetup]::Create($InfPath)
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

$PackageDirectory = (Resolve-Path $PackageDirectory).Path
$MonitorDirectory = Join-Path $PackageDirectory 'drivers\monitor'
$VirtualDirectory = Join-Path $PackageDirectory 'drivers\virtual'
$CertificatePath = Join-Path $PackageDirectory 'driver-test.cer'
$MonitorInf = Join-Path $MonitorDirectory 'com_monitor.inf'
$VirtualPortInf = Join-Path $VirtualDirectory 'com_virtual_port.inf'
$VirtualBusInf = Join-Path $VirtualDirectory 'com_virtual_bus.inf'
$Catalogs = @(
    (Join-Path $MonitorDirectory 'com_monitor.cat'),
    (Join-Path $VirtualDirectory 'com_virtual_port.cat'),
    (Join-Path $VirtualDirectory 'com_virtual_bus.cat')
)
$RequiredFiles = @(
    $MonitorInf,
    (Join-Path $MonitorDirectory 'com_monitor.sys'),
    $VirtualPortInf,
    (Join-Path $VirtualDirectory 'com_virtual_port.sys'),
    $VirtualBusInf,
    (Join-Path $VirtualDirectory 'com_virtual.sys'),
    $CertificatePath
) + $Catalogs
foreach ($Path in $RequiredFiles) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Unified driver package file is missing: $Path"
    }
}

$Signatures = @($Catalogs | ForEach-Object {
        Get-AuthenticodeSignature -LiteralPath $_
    })
if ($Signatures.Count -ne 3 -or
    ($Signatures | Where-Object { -not $_.SignerCertificate })) {
    throw 'Every driver catalog must have an Authenticode signer.'
}
$SignerThumbprints =
    @($Signatures.SignerCertificate.Thumbprint | Sort-Object -Unique)
if ($SignerThumbprints.Count -ne 1) {
    throw 'All driver catalogs must be signed by the same certificate.'
}
$Certificate =
    [Security.Cryptography.X509Certificates.X509Certificate2]::new(
        $CertificatePath)
if ($Certificate.Thumbprint -ne $SignerThumbprints[0]) {
    throw 'driver-test.cer does not match the catalog signer.'
}
if ($ValidateOnly) {
    Write-Host (
        'Unified package validation succeeded. Catalog signature status: ' +
        (($Signatures.Status | Sort-Object -Unique) -join ', '))
    exit 0
}

Assert-Administrator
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
        throw 'Catalog signature validation failed after trusting driver-test.cer.'
    }
}

$SuiteComplete = (Test-MonitorComplete) -and (Test-VirtualComplete)
if ($SuiteComplete -and -not $ForceReinstall) {
    Write-Host 'The complete SerialPort.Helper driver suite is already installed.'
    exit 0
}

if (-not (Test-CurrentBootTestSigning)) {
    if ($NonInteractive) {
        throw 'TEST_SIGNING_REQUIRED: Windows is not booted in Test Signing mode.'
    }
    Write-Warning 'Windows is not currently booted in Test Signing mode.'
    $Answer = Read-Host 'Enable Test Signing and restart Windows now? [y/N]'
    if ($Answer -notmatch '^(?i:y|yes)$') {
        throw 'Installation cancelled because Test Signing is disabled.'
    }
    & bcdedit.exe /set testsigning on
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not enable Test Signing. Check Secure Boot and BitLocker policy.'
    }
    Restart-Computer -Force
    exit 3010
}

if ((Test-AnySuiteState) -or $ForceReinstall) {
    Write-Warning 'Removing the existing driver suite before reinstallation.'
    $UninstallExit = Invoke-FullUninstall
    if ($UninstallExit -ne 0) {
        if ($UninstallExit -eq 3010) {
            Write-Warning 'A restart is required before the driver suite can be reinstalled.'
            exit 3010
        }
        throw "Existing driver suite removal failed with exit code $UninstallExit."
    }
}

$RebootRequired = $false
try {
    Write-Host 'Installing com-monitor and registering the Ports-class filter...'
    if (Install-MonitorPackage -InfPath $MonitorInf) {
        $RebootRequired = $true
    }
    Set-KmdfServiceBinding
    if (-not (Test-MonitorComplete)) {
        throw 'com-monitor installation did not produce a complete service/filter state.'
    }

    Write-Host 'Staging the com-virtual port and bus packages...'
    & pnputil.exe /add-driver $VirtualPortInf
    if ($LASTEXITCODE -ne 0) {
        throw "Could not stage com_virtual_port.inf (exit $LASTEXITCODE)."
    }
    & pnputil.exe /add-driver $VirtualBusInf
    if ($LASTEXITCODE -ne 0) {
        throw "Could not stage com_virtual_bus.inf (exit $LASTEXITCODE)."
    }

    Write-Host 'Creating ROOT\COMVIRTUAL_BUS...'
    if (Add-VirtualRootDevice -InfPath (Resolve-Path $VirtualBusInf).Path) {
        $RebootRequired = $true
    }
    if (-not (Test-VirtualComplete)) {
        throw 'com-virtual installation did not produce a complete device/service state.'
    }
}
catch {
    $OriginalError = $_
    Write-Warning 'Installation failed. Removing the entire driver suite...'
    $RollbackExit = Invoke-FullUninstall
    $RollbackText = if ($RollbackExit -eq 0) {
        'Full rollback completed.'
    } elseif ($RollbackExit -eq 3010) {
        'Rollback requires a Windows restart.'
    } else {
        "Rollback also failed with exit code $RollbackExit."
    }
    throw "$($OriginalError.Exception.Message) $RollbackText"
}

if ($RestartPorts) {
    Write-Warning 'Restarting all Ports-class devices; serial connections will be interrupted.'
    & (Join-Path $ScriptDirectory 'restart-ports.ps1')
} else {
    $RebootRequired = $true
}

Write-Host 'SerialPort.Helper driver suite installation completed.'
if ($RebootRequired) {
    Write-Warning 'Restart Windows to finish attaching the monitor to existing serial ports.'
    exit 3010
}
exit 0
