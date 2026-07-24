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

        [DllImport("newdev.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        private static extern bool DiInstallDriverW(
            IntPtr parentWindow,
            string infPath,
            UInt32 flags,
            [MarshalAs(UnmanagedType.Bool)] out bool needReboot);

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
    }
}
'@
    }

    return [ComMonitorNative.DriverInstaller]::Install($InfPath)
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

# Preserve all existing class filters and append com-monitor only once.
$Existing = Get-PortsUpperFilters
if (-not ($Existing | Where-Object {
            [string]::Equals($_, $ServiceName, [StringComparison]::OrdinalIgnoreCase)
        })) {
    Set-ItemProperty -Path $ClassKey -Name UpperFilters -Type MultiString `
        -Value @($Existing + $ServiceName)
}

Write-Host 'com-monitor is registered as a Ports-class Upper Filter.'
if ($RestartPorts -or $IsReinstall) {
    Write-Warning 'Restarting all Ports-class devices. Existing serial connections will be interrupted.'
    & pnputil.exe /restart-device /class Ports
    if ($LASTEXITCODE -ne 0) {
        Write-Warning 'PnPUtil could not restart the Ports class. Restart Windows before using the driver.'
    }
} else {
    Write-Host 'Restart Windows, or install with -RestartPorts, to attach the filter to existing device stacks.'
}
if ($SetupRebootRequired) {
    Write-Host 'Windows reported that a reboot is required to finish the driver package installation.'
}
