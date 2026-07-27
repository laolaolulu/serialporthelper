[CmdletBinding()]
param(
    [string]$PackageDirectory = 'C:\SerialPortHelper\driver-monitor\target\x86_64-pc-windows-msvc\release\package',
    [switch]$RestartPorts,
    [switch]$ForceReinstall
)

$ErrorActionPreference = 'Stop'
$ServiceName = 'com-monitor'
$ClassKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'

function Assert-Administrator {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run this script from an elevated PowerShell window.'
    }
}

function Test-CurrentBootTestSigning {
    if (-not ('ComMonitorNative.CodeIntegrity' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace ComMonitorNative
{
    public static class CodeIntegrity
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct SYSTEM_CODEINTEGRITY_INFORMATION
        {
            public UInt32 Length;
            public UInt32 CodeIntegrityOptions;
        }

        [DllImport("ntdll.dll")]
        private static extern Int32 NtQuerySystemInformation(
            Int32 systemInformationClass,
            ref SYSTEM_CODEINTEGRITY_INFORMATION information,
            UInt32 informationLength,
            IntPtr returnLength);

        public static bool IsTestSigningEnabled()
        {
            SYSTEM_CODEINTEGRITY_INFORMATION information =
                new SYSTEM_CODEINTEGRITY_INFORMATION();
            information.Length =
                (UInt32)Marshal.SizeOf(typeof(SYSTEM_CODEINTEGRITY_INFORMATION));
            Int32 status = NtQuerySystemInformation(
                103, ref information, information.Length, IntPtr.Zero);
            if (status != 0)
            {
                throw new InvalidOperationException(
                    "NtQuerySystemInformation failed: 0x" +
                    status.ToString("X8"));
            }
            return (information.CodeIntegrityOptions & 0x2u) != 0;
        }
    }
}
'@
    }
    return [ComMonitorNative.CodeIntegrity]::IsTestSigningEnabled()
}

function Install-DriverPackage {
    param(
        [Parameter(Mandatory = $true)]
        [string]$InfPath
    )

    if (-not ('ComMonitorNative.DriverInstaller' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;

namespace ComMonitorNative
{
    public static class DriverInstaller
    {
        private const UInt32 DIIRFLAG_FORCE_INF = 0x00000002;
        private const UInt32 DIOCR_INSTALLER = 0x00000001;
        private const UInt32 KEY_READ_WRITE = 0x0002001F;
        private const UInt32 INF_STYLE_WIN4 = 0x00000002;
        private const UInt32 SPINST_REGISTRY = 0x00000004;
        private static readonly IntPtr INVALID_HANDLE_VALUE = new IntPtr(-1);

        [DllImport("newdev.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool DiInstallDriverW(
            IntPtr parentWindow,
            string infPath,
            UInt32 flags,
            [MarshalAs(UnmanagedType.Bool)] out bool needReboot);

        [DllImport("setupapi.dll", EntryPoint = "SetupDiOpenClassRegKey", SetLastError = true)]
        private static extern IntPtr SetupDiOpenClassRegKey(
            ref Guid classGuid,
            UInt32 samDesired,
            UInt32 flags);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr SetupOpenInfFileW(
            string fileName,
            string infClass,
            UInt32 infStyle,
            out UInt32 errorLine);

        [DllImport("setupapi.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool SetupInstallFromInfSectionW(
            IntPtr owner,
            IntPtr infHandle,
            string sectionName,
            UInt32 flags,
            IntPtr relativeKeyRoot,
            string sourceRootPath,
            UInt32 copyFlags,
            IntPtr callback,
            IntPtr context,
            IntPtr deviceInfoSet,
            IntPtr deviceInfoData);

        [DllImport("setupapi.dll")]
        private static extern void SetupCloseInfFile(IntPtr infHandle);

        [DllImport("advapi32.dll")]
        private static extern Int32 RegCloseKey(IntPtr key);

        public static bool Install(string infPath)
        {
            bool needReboot;
            if (!DiInstallDriverW(
                    IntPtr.Zero, infPath, DIIRFLAG_FORCE_INF, out needReboot))
            {
                throw new Win32Exception(Marshal.GetLastWin32Error());
            }
            return needReboot;
        }

        public static void RegisterPortsClassFilter(string infPath)
        {
            Guid portsClass = new Guid(
                "4D36E978-E325-11CE-BFC1-08002BE10318");
            IntPtr classKey = SetupDiOpenClassRegKey(
                ref portsClass, KEY_READ_WRITE, DIOCR_INSTALLER);
            if (classKey == INVALID_HANDLE_VALUE)
            {
                throw new Win32Exception(Marshal.GetLastWin32Error());
            }

            IntPtr infHandle = INVALID_HANDLE_VALUE;
            try
            {
                UInt32 errorLine;
                infHandle = SetupOpenInfFileW(
                    infPath, null, INF_STYLE_WIN4, out errorLine);
                if (infHandle == INVALID_HANDLE_VALUE)
                {
                    throw new Win32Exception(
                        Marshal.GetLastWin32Error(),
                        "SetupOpenInfFile failed at line " + errorLine);
                }
                if (!SetupInstallFromInfSectionW(
                        IntPtr.Zero,
                        infHandle,
                        "ComMonitor.PortsClassFilter",
                        SPINST_REGISTRY,
                        classKey,
                        null,
                        0,
                        IntPtr.Zero,
                        IntPtr.Zero,
                        IntPtr.Zero,
                        IntPtr.Zero))
                {
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                }
            }
            finally
            {
                if (infHandle != INVALID_HANDLE_VALUE)
                {
                    SetupCloseInfFile(infHandle);
                }
                RegCloseKey(classKey);
            }
        }
    }
}
'@
    }

    return [ComMonitorNative.DriverInstaller]::Install($InfPath)
}

function Set-KmdfServiceBinding {
    $RuntimePath = 'HKLM:\SYSTEM\CurrentControlSet\Services\Wdf01000\Parameters'
    $Runtime = Get-ItemProperty -Path $RuntimePath -ErrorAction Stop
    if ($null -eq $Runtime.MajorVersion -or $null -eq $Runtime.MinorVersion) {
        throw 'The installed KMDF runtime version could not be determined.'
    }

    $BindingPath = "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName\Parameters\Wdf"
    New-Item -Path $BindingPath -Force | Out-Null
    New-ItemProperty -Path $BindingPath -Name KmdfLibraryVersion `
        -PropertyType String -Value '1.25' -Force | Out-Null
    New-ItemProperty -Path $BindingPath -Name WdfMajorVersion `
        -PropertyType DWord -Value ([int]$Runtime.MajorVersion) -Force | Out-Null
    New-ItemProperty -Path $BindingPath -Name WdfMinorVersion `
        -PropertyType DWord -Value ([int]$Runtime.MinorVersion) -Force | Out-Null
}

function Get-PortsUpperFilters {
    return @((Get-ItemProperty -Path $ClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue).UpperFilters) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}

function Test-ComMonitorInstalled {
    $ServiceExists = Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName"
    $FilterExists = (Get-PortsUpperFilters) |
        Where-Object {
            [string]::Equals($_, $ServiceName, [StringComparison]::OrdinalIgnoreCase)
        }
    return $ServiceExists -or [bool]$FilterExists
}

Assert-Administrator

$PackageDirectory = (Resolve-Path $PackageDirectory).Path
$InfPath = Join-Path $PackageDirectory 'com_monitor.inf'
$SysPath = Join-Path $PackageDirectory 'com_monitor.sys'
$CatPath = Join-Path $PackageDirectory 'com_monitor.cat'
foreach ($RequiredPath in @($InfPath, $SysPath, $CatPath)) {
    if (-not (Test-Path $RequiredPath)) {
        throw "Driver package file is missing: $RequiredPath. Run cargo make in driver-monitor first."
    }
}
$CatalogSignature = Get-AuthenticodeSignature -FilePath $CatPath
if (-not $CatalogSignature.SignerCertificate) {
    throw 'com_monitor.cat is unsigned. Sign it with the test certificate before installation.'
}

if (-not (Test-CurrentBootTestSigning)) {
    Write-Warning 'Windows is not currently booted in Test Signing mode.'
    Write-Warning 'Test Signing displays a desktop watermark and may require Secure Boot to be disabled.'
    $TestModeAnswer = Read-Host 'Enable Test Signing and restart Windows now? [y/N]'
    if ($TestModeAnswer -notmatch '^(?i:y|yes)$') {
        Write-Host 'Cancelled. Boot configuration and driver state were not changed.'
        exit 0
    }

    & bcdedit.exe /set testsigning on
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not enable Test Signing. Check Secure Boot, BitLocker policy, and administrator rights.'
    }
    Write-Host 'Test Signing was enabled in BCD. Run this installer again after the restart.'
    Restart-Computer -Force
    exit 0
}

$IsReinstall = Test-ComMonitorInstalled
if ($IsReinstall -and -not $ForceReinstall) {
    Write-Warning 'com-monitor is already installed. Reinstallation temporarily disconnects every Ports-class device.'
    $Answer = Read-Host 'Uninstall the existing driver and reinstall it? [y/N]'
    if ($Answer -notmatch '^(?i:y|yes)$') {
        Write-Host 'Cancelled. The installed driver was not changed.'
        exit 0
    }
}

if ($IsReinstall) {
    Write-Host 'Uninstalling the existing com-monitor driver...'
    & (Join-Path $PSScriptRoot 'uninstall.ps1') -RestartPorts -DeleteService -Quiet
    if ($LASTEXITCODE -ne 0) {
        throw "Existing driver removal failed with exit code $LASTEXITCODE."
    }
    if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName") {
        throw 'The old driver is still in use. Close all \\.\com-monitor handles, restart Windows, and run this installer again.'
    }
}

Write-Host "Installing com-monitor from $PackageDirectory..."
$SetupRebootRequired = Install-DriverPackage -InfPath $InfPath
if (-not (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName")) {
    throw 'The INF did not create the com-monitor service. Check SetupAPI.dev.log and the package signature.'
}
Set-KmdfServiceBinding

# Apply the INF HKR AddReg section with the Ports class key as RelativeKeyRoot.
[ComMonitorNative.DriverInstaller]::RegisterPortsClassFilter($InfPath)
$RegisteredFilters = Get-PortsUpperFilters
if (-not ($RegisteredFilters | Where-Object {
            [string]::Equals($_, $ServiceName, [StringComparison]::OrdinalIgnoreCase)
        })) {
    throw 'SetupInstallFromInfSection did not register com-monitor in Ports UpperFilters.'
}

Write-Host 'com-monitor is registered as a Ports-class Upper Filter.'
if ($RestartPorts -or $IsReinstall) {
    Write-Warning 'Restarting all Ports-class devices. Existing serial connections will be interrupted.'
    & (Join-Path $PSScriptRoot 'restart-ports.ps1')
    if ($LASTEXITCODE -ne 0) {
        Write-Warning 'Not every Ports-class device restarted. Restart Windows before using the driver.'
    }
} else {
    Write-Host 'Restart Windows, or install with -RestartPorts, to attach the filter to existing device stacks.'
}
if ($SetupRebootRequired) {
    Write-Host 'Windows reported that a reboot is required to finish the driver package installation.'
}
