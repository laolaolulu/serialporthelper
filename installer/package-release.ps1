[CmdletBinding()]
param(
    [string]$RepositoryRoot = '',
    [string]$OutputPath = ''
)

$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($RepositoryRoot)) {
    $RepositoryRoot = Split-Path $PSScriptRoot -Parent
}
$RepositoryRoot = (Resolve-Path -LiteralPath $RepositoryRoot).Path
$PackageRoot = Join-Path $RepositoryRoot 'installer'
if ([string]::IsNullOrWhiteSpace($OutputPath)) {
    $OutputPath =
        Join-Path $RepositoryRoot 'artifacts\com-tool-windows-x64.zip'
}
$OutputPath = [IO.Path]::GetFullPath($OutputPath)

$RelativeFiles = @(
    'com_tool.inf', 'com_tool.sys', 'com_tool.cat',
    'com_virtual.inf', 'com_virtual.sys', 'com_virtual.cat',
    'driver-test.cer',
    'install.cmd', 'install.ps1',
    'uninstall.cmd', 'uninstall.ps1',
    'restart-ports.ps1',
    'README.md',
    'include\com_virtual.h',
    'docs\protocol.md'
)
foreach ($Relative in $RelativeFiles) {
    $Source = Join-Path $PackageRoot $Relative
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) {
        throw "Required release file is missing: $Source"
    }
}

$Catalogs = @(
    (Join-Path $PackageRoot 'com_tool.cat'),
    (Join-Path $PackageRoot 'com_virtual.cat')
)
$Signatures = @($Catalogs | ForEach-Object {
        Get-AuthenticodeSignature -LiteralPath $_
    })
if ($Signatures.Count -ne 2 -or
    ($Signatures | Where-Object { -not $_.SignerCertificate })) {
    throw 'Both driver catalogs must be signed before packaging.'
}
$Thumbprints = @(
    $Signatures.SignerCertificate.Thumbprint | Sort-Object -Unique)
if ($Thumbprints.Count -ne 1) {
    throw 'The driver catalogs must share one signer.'
}
$Certificate =
    [Security.Cryptography.X509Certificates.X509Certificate2]::new(
        (Join-Path $PackageRoot 'driver-test.cer'))
if ($Certificate.Thumbprint -ne $Thumbprints[0]) {
    throw 'driver-test.cer does not match the catalog signer.'
}

$StagingParent = Join-Path ([IO.Path]::GetTempPath()) (
    'com-tool-package-' + [Guid]::NewGuid().ToString('N'))
$StagingRoot = Join-Path $StagingParent 'com-tool'
try {
    New-Item -ItemType Directory -Path $StagingRoot -Force | Out-Null
    foreach ($Relative in $RelativeFiles) {
        $Target = Join-Path $StagingRoot $Relative
        New-Item -ItemType Directory -Path (Split-Path -Parent $Target) `
            -Force | Out-Null
        Copy-Item -LiteralPath (Join-Path $PackageRoot $Relative) `
            -Destination $Target -Force
    }
    if (Get-ChildItem -LiteralPath $StagingRoot -Recurse -Filter '*.pfx') {
        throw 'Release staging unexpectedly contains private-key material.'
    }

    $OutputDirectory = Split-Path -Parent $OutputPath
    New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
    Remove-Item -LiteralPath $OutputPath -Force -ErrorAction SilentlyContinue
    Compress-Archive -LiteralPath $StagingRoot -DestinationPath $OutputPath
}
finally {
    if (Test-Path -LiteralPath $StagingParent) {
        Remove-Item -LiteralPath $StagingParent -Recurse -Force
    }
}

Write-Host "Created private-key-free release package: $OutputPath"
