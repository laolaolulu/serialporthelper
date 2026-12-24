# Test-sign both x64 driver packages with the local WDR test certificate
# and sync the signed outputs to both SDK asset directories by default.

[CmdletBinding()]
param(
    [switch]$SkipSyncSdkAssets
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'wdk-tools.ps1')

# Match windows-drivers-rs convention: store the test cert in CurrentUser\WDRTestCertStore.
$CertificateStore = 'WDRTestCertStore'
$CertificateName = 'WDRLocalTestCert'
$InstallerRoot = Join-Path (Split-Path -Parent $PSScriptRoot) 'installer'
$CertificatePath = Join-Path $InstallerRoot 'WDRLocalTestCert.cer'

$CertMgr = Find-WdkTool certmgr.exe
$MakeCert = Find-WdkTool makecert.exe
$SignTool = Find-WdkTool signtool.exe
$Inf2Cat = Find-WdkTool Inf2Cat.exe @('x64', 'x86')

# CertMgr returns -1 for a missing store on first use.
$LookupResult = 1
if (Test-Path "Cert:\CurrentUser\$CertificateStore") {
    & $CertMgr -put -s $CertificateStore -c -n $CertificateName $CertificatePath
    $LookupResult = $LASTEXITCODE
}
if ($LookupResult -eq 1) {
    Invoke-NativeTool $MakeCert @(
        '-r', '-pe', '-a', 'SHA256',
        '-eku', '1.3.6.1.5.5.7.3.3',
        '-ss', $CertificateStore,
        '-n', "CN=$CertificateName",
        $CertificatePath
    ) 'automatic test certificate generation'
}
elseif ($LookupResult -ne 0) {
    throw "Certificate lookup failed with exit code $LookupResult."
}

# Build and verify SYS/INF first; CAT must be generated after SYS signing so hashes match.
& (Join-Path $PSScriptRoot 'build.ps1') -SkipInf2Cat

# Sign driver binaries before generating catalog files.
foreach ($DriverName in @('com_tool.sys', 'com_virtual.sys')) {
    $Driver = Join-Path $InstallerRoot $DriverName
    Invoke-NativeTool $SignTool @(
        'sign', '/v', '/fd', 'SHA256',
        '/s', $CertificateStore, '/n', $CertificateName,
        $Driver
    ) "SignTool for $DriverName"
}
Invoke-NativeTool $Inf2Cat @(
    "/driver:$InstallerRoot", '/os:10_X64'
) 'Inf2Cat'

# Sign both catalog files with the same certificate so the installer only imports one public cert.
foreach ($CatalogName in @('com_tool.cat', 'com_virtual.cat')) {
    $Catalog = Join-Path $InstallerRoot $CatalogName
    if (-not (Test-Path -LiteralPath $Catalog -PathType Leaf)) {
        throw "Catalog not found: $Catalog"
    }
    Invoke-NativeTool $SignTool @(
        'sign', '/v', '/fd', 'SHA256',
        '/s', $CertificateStore, '/n', $CertificateName,
        $Catalog
    ) "SignTool for $CatalogName"
}

Write-Host "Test-signed both driver packages with $CertificateName."

if (-not $SkipSyncSdkAssets) {
    & (Join-Path $InstallerRoot 'prepare-sdk-assets.ps1')
}
