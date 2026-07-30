[CmdletBinding()]
param([string]$RepositoryRoot)

$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($RepositoryRoot)) {
    $RepositoryRoot = Split-Path $PSScriptRoot -Parent
}
$RepositoryRoot = (Resolve-Path $RepositoryRoot).Path
$PackageRoot = Join-Path $RepositoryRoot 'installer'
$Destinations = @(
    (Join-Path $RepositoryRoot 'sdk-net\DriverAssets'),
    (Join-Path $RepositoryRoot 'sdk-rust\assets')
)
$RelativeFiles = @(
    'install.ps1',
    'uninstall.ps1',
    'restart-ports.ps1',
    'WDRLocalTestCert.cer',
    'com_tool.inf',
    'com_tool.sys',
    'com_tool.cat',
    'com_virtual.inf',
    'com_virtual.sys',
    'com_virtual.cat'
)
$ObsoleteFiles = @(
    'driver-test.cer',
    'com_monitor.inf', 'com_monitor.sys', 'com_monitor.cat',
    'com_virtual_bus.inf', 'com_virtual_bus.cat',
    'com_virtual_port.inf', 'com_virtual_port.sys', 'com_virtual_port.cat'
)

foreach ($Relative in $RelativeFiles) {
    $Source = Join-Path $PackageRoot $Relative
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) {
        throw "Required unified SDK asset is missing: $Source"
    }
}

$Catalogs = $RelativeFiles |
    Where-Object { $_ -like '*.cat' } |
    ForEach-Object { Join-Path $PackageRoot $_ }
$Signatures = @($Catalogs | ForEach-Object {
        Get-AuthenticodeSignature -LiteralPath $_
    })
if ($Signatures | Where-Object { -not $_.SignerCertificate }) {
    throw 'Every embedded driver catalog must be signed.'
}
$Thumbprints = @(
    $Signatures.SignerCertificate.Thumbprint | Sort-Object -Unique)
if ($Thumbprints.Count -ne 1) {
    throw 'Embedded driver catalogs do not share one signer.'
}
$Certificate =
    [Security.Cryptography.X509Certificates.X509Certificate2]::new(
        (Join-Path $PackageRoot 'WDRLocalTestCert.cer'))
if ($Certificate.Thumbprint -ne $Thumbprints[0]) {
    throw 'WDRLocalTestCert.cer does not match the embedded catalog signer.'
}

foreach ($Destination in $Destinations) {
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    if (Get-ChildItem -LiteralPath $Destination -Recurse -Filter '*.pfx' `
            -ErrorAction SilentlyContinue) {
        throw "SDK asset directory contains forbidden private-key material: $Destination"
    }
    foreach ($Relative in $ObsoleteFiles) {
        Remove-Item -LiteralPath (Join-Path $Destination $Relative) -Force `
            -ErrorAction SilentlyContinue
    }
    foreach ($Relative in $RelativeFiles) {
        $Source = Join-Path $PackageRoot $Relative
        $Target = Join-Path $Destination $Relative
        $TargetDirectory = Split-Path -Parent $Target
        New-Item -ItemType Directory -Path $TargetDirectory -Force |
            Out-Null
        Copy-Item -LiteralPath $Source -Destination $Target -Force
    }
}

Write-Host 'Prepared unified laolaolulu.serialport SDK driver assets.'
