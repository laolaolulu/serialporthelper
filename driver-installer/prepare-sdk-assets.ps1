[CmdletBinding()]
param([string]$RepositoryRoot)

$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($RepositoryRoot)) {
    $RepositoryRoot = Split-Path $PSScriptRoot -Parent
}
$RepositoryRoot = (Resolve-Path $RepositoryRoot).Path
$PackageRoot = Join-Path $RepositoryRoot 'driver-installer'
$Destinations = @(
    (Join-Path $RepositoryRoot 'sdk-net\DriverAssets'),
    (Join-Path $RepositoryRoot 'sdk-rust\assets')
)
$RelativeFiles = @(
    'install.ps1',
    'uninstall.ps1',
    'restart-ports.ps1',
    'driver-test.cer',
    'drivers\monitor\com_monitor.inf',
    'drivers\monitor\com_monitor.sys',
    'drivers\monitor\com_monitor.cat',
    'drivers\virtual\com_virtual_bus.inf',
    'drivers\virtual\com_virtual.sys',
    'drivers\virtual\com_virtual_bus.cat',
    'drivers\virtual\com_virtual_port.inf',
    'drivers\virtual\com_virtual_port.sys',
    'drivers\virtual\com_virtual_port.cat'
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
        (Join-Path $PackageRoot 'driver-test.cer'))
if ($Certificate.Thumbprint -ne $Thumbprints[0]) {
    throw 'driver-test.cer does not match the embedded catalog signer.'
}

foreach ($Destination in $Destinations) {
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    if (Get-ChildItem -LiteralPath $Destination -Recurse -Filter '*.pfx' `
            -ErrorAction SilentlyContinue) {
        throw "SDK asset directory contains forbidden private-key material: $Destination"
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

Write-Host 'Prepared unified SerialPort.Helper SDK driver assets.'
