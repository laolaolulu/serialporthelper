[CmdletBinding()]
param(
    [switch]$ForceReinstall,
    [switch]$TrustTestCertificate
)

$ErrorActionPreference = 'Stop'
$PackageDirectory = $PSScriptRoot
$PortInf = Join-Path $PackageDirectory 'com_virtual_port.inf'
$BusInf = Join-Path $PackageDirectory 'com_virtual_bus.inf'
$BusCat = Join-Path $PackageDirectory 'com_virtual_bus.cat'
$PortCat = Join-Path $PackageDirectory 'com_virtual_port.cat'
$TestCertificate = Join-Path $PackageDirectory 'com-virtual-test.cer'

$Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run install.ps1 from an elevated PowerShell window.'
}
foreach ($Path in @($PortInf, $BusInf, $BusCat, $PortCat)) {
    if (-not (Test-Path $Path)) {
        throw "Driver package file not found: $Path"
    }
}

$CatalogSignatures = Get-AuthenticodeSignature $BusCat, $PortCat
if ($CatalogSignatures.Count -ne 2 -or
    ($CatalogSignatures | Where-Object { -not $_.SignerCertificate })) {
    throw 'One or both driver catalogs are unsigned.'
}
$SignerThumbprints = $CatalogSignatures.SignerCertificate.Thumbprint |
    Sort-Object -Unique
if ($SignerThumbprints.Count -ne 1) {
    throw 'The bus and port catalogs were not signed by the same certificate.'
}
if ($CatalogSignatures | Where-Object Status -ne 'Valid') {
    if (-not $TrustTestCertificate) {
        throw ('The shared test certificate is not trusted. Re-run with ' +
            '-TrustTestCertificate after reviewing com-virtual-test.cer.')
    }
    if (-not (Test-Path $TestCertificate)) {
        throw "Public test certificate not found: $TestCertificate"
    }
    $Certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new(
        $TestCertificate)
    if ($Certificate.Thumbprint -ne $SignerThumbprints[0]) {
        throw 'com-virtual-test.cer does not match the catalog signer.'
    }
    foreach ($Store in @(
            'Cert:\LocalMachine\Root',
            'Cert:\LocalMachine\TrustedPublisher'
        )) {
        if (-not (Get-ChildItem $Store |
                Where-Object Thumbprint -eq $Certificate.Thumbprint)) {
            Import-Certificate -FilePath $TestCertificate `
                -CertStoreLocation $Store | Out-Null
        }
    }
    $CatalogSignatures = Get-AuthenticodeSignature $BusCat, $PortCat
    if ($CatalogSignatures | Where-Object Status -ne 'Valid') {
        throw 'Catalog signature validation still fails after trusting the test certificate.'
    }
}

$Existing = Get-PnpDevice -ErrorAction SilentlyContinue |
    Where-Object { $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' }
if ($Existing -and $ForceReinstall) {
    foreach ($Device in $Existing) {
        & pnputil.exe /remove-device $Device.InstanceId /subtree
        if ($LASTEXITCODE -ne 0) {
            throw "Could not remove existing device $($Device.InstanceId)."
        }
    }
    $Existing = $null
}

& pnputil.exe /add-driver $PortInf
if ($LASTEXITCODE -ne 0) {
    throw 'Could not add com_virtual_port.inf to the Driver Store.'
}
& pnputil.exe /add-driver $BusInf
if ($LASTEXITCODE -ne 0) {
    throw 'Could not add com_virtual_bus.inf to the Driver Store.'
}

if (-not $Existing) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class ComVirtualSetup {
    [StructLayout(LayoutKind.Sequential)]
    public struct SP_DEVINFO_DATA {
        public UInt32 cbSize;
        public Guid ClassGuid;
        public UInt32 DevInst;
        public UIntPtr Reserved;
    }

    [DllImport("setupapi.dll", SetLastError=true)]
    static extern IntPtr SetupDiCreateDeviceInfoList(
        ref Guid ClassGuid, IntPtr hwndParent);

    [DllImport("setupapi.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool SetupDiCreateDeviceInfo(
        IntPtr DeviceInfoSet, string DeviceName, ref Guid ClassGuid,
        string DeviceDescription, IntPtr hwndParent, UInt32 CreationFlags,
        ref SP_DEVINFO_DATA DeviceInfoData);

    [DllImport("setupapi.dll", SetLastError=true)]
    static extern bool SetupDiSetDeviceRegistryProperty(
        IntPtr DeviceInfoSet, ref SP_DEVINFO_DATA DeviceInfoData,
        UInt32 Property, byte[] PropertyBuffer, UInt32 PropertyBufferSize);

    [DllImport("setupapi.dll", SetLastError=true)]
    static extern bool SetupDiCallClassInstaller(
        UInt32 InstallFunction, IntPtr DeviceInfoSet,
        ref SP_DEVINFO_DATA DeviceInfoData);

    [DllImport("setupapi.dll")]
    static extern bool SetupDiDestroyDeviceInfoList(IntPtr DeviceInfoSet);

    [DllImport("newdev.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool UpdateDriverForPlugAndPlayDevices(
        IntPtr hwndParent, string HardwareId, string FullInfPath,
        UInt32 InstallFlags, out bool RebootRequired);

    public static bool Create(string infPath, out bool rebootRequired) {
        Guid systemClass = new Guid("4D36E97D-E325-11CE-BFC1-08002BE10318");
        IntPtr set = SetupDiCreateDeviceInfoList(ref systemClass, IntPtr.Zero);
        if (set == new IntPtr(-1)) Marshal.ThrowExceptionForHR(Marshal.GetHRForLastWin32Error());
        try {
            var data = new SP_DEVINFO_DATA();
            data.cbSize = (UInt32)Marshal.SizeOf<SP_DEVINFO_DATA>();
            const UInt32 DICD_GENERATE_ID = 1;
            if (!SetupDiCreateDeviceInfo(set, "com-virtual virtual serial bus",
                ref systemClass, "com-virtual virtual serial bus", IntPtr.Zero,
                DICD_GENERATE_ID, ref data))
                Marshal.ThrowExceptionForHR(Marshal.GetHRForLastWin32Error());
            byte[] hardwareId = System.Text.Encoding.Unicode.GetBytes(
                "ROOT\\COMVIRTUAL_BUS\0\0");
            const UInt32 SPDRP_HARDWAREID = 1;
            if (!SetupDiSetDeviceRegistryProperty(set, ref data,
                SPDRP_HARDWAREID, hardwareId, (UInt32)hardwareId.Length))
                Marshal.ThrowExceptionForHR(Marshal.GetHRForLastWin32Error());
            const UInt32 DIF_REGISTERDEVICE = 0x19;
            if (!SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set, ref data))
                Marshal.ThrowExceptionForHR(Marshal.GetHRForLastWin32Error());
        } finally {
            SetupDiDestroyDeviceInfoList(set);
        }
        const UInt32 INSTALLFLAG_FORCE = 1;
        if (!UpdateDriverForPlugAndPlayDevices(IntPtr.Zero,
            "ROOT\\COMVIRTUAL_BUS", infPath, INSTALLFLAG_FORCE,
            out rebootRequired))
            Marshal.ThrowExceptionForHR(Marshal.GetHRForLastWin32Error());
        return true;
    }
}
'@
    $RebootRequired = $false
    [void][ComVirtualSetup]::Create((Resolve-Path $BusInf).Path, [ref]$RebootRequired)
    Write-Host 'Created ROOT\COMVIRTUAL_BUS and installed com-virtual.'
    if ($RebootRequired) {
        Write-Warning 'Windows requested a restart to finish driver installation.'
    }
}
else {
    Write-Host 'com-virtual root bus already exists.'
    & pnputil.exe /scan-devices
}
