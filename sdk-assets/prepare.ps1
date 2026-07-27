[CmdletBinding()]
param(
    [string]$RepositoryRoot
)

$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($RepositoryRoot)) {
    $RepositoryRoot = Split-Path $PSScriptRoot -Parent
}

$PackageRoot = Join-Path $RepositoryRoot 'driver-monitor\target\x86_64-pc-windows-msvc\release\package'
$Installer = Join-Path $RepositoryRoot 'driver-installer\install.ps1'
$Destinations = @(
    (Join-Path $RepositoryRoot 'sdk-net\DriverAssets'),
    (Join-Path $RepositoryRoot 'sdk-rust\assets')
)
$Files = @(
    (Join-Path $PackageRoot 'com_monitor.inf'),
    (Join-Path $PackageRoot 'com_monitor.sys'),
    (Join-Path $PackageRoot 'com_monitor.cat'),
    $Installer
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
