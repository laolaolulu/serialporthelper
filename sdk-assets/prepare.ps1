[CmdletBinding()]
param(
    [string]$RepositoryRoot
)

$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($RepositoryRoot)) {
    $RepositoryRoot = Split-Path $PSScriptRoot -Parent
}

$PackageRoot = Join-Path $RepositoryRoot 'driver-installer'
$Installer = Join-Path $RepositoryRoot 'driver-installer\install.ps1'
$Uninstaller = Join-Path $RepositoryRoot 'driver-installer\uninstall.ps1'
$PortRestarter = Join-Path $RepositoryRoot 'driver-installer\restart-ports.ps1'
$Destinations = @(
    (Join-Path $RepositoryRoot 'sdk-net\DriverAssets'),
    (Join-Path $RepositoryRoot 'sdk-rust\assets')
)
$Files = @(
    (Join-Path $PackageRoot 'com_monitor.inf'),
    (Join-Path $PackageRoot 'com_monitor.sys'),
    (Join-Path $PackageRoot 'com_monitor.cat'),
    $Installer,
    $Uninstaller,
    $PortRestarter
)

foreach ($File in $Files) {
    if (-not (Test-Path -LiteralPath $File -PathType Leaf)) {
        throw "Required SDK asset is missing: $File"
    }
}

$Signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $PackageRoot 'com_monitor.cat')
if ($null -eq $Signature.SignerCertificate) {
    throw 'com_monitor.cat has no Authenticode signer certificate.'
}

foreach ($Destination in $Destinations) {
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    foreach ($File in $Files) {
        Copy-Item -LiteralPath $File -Destination $Destination -Force
    }
}

Write-Host 'Prepared SerialPort.Monitor SDK driver assets.'
