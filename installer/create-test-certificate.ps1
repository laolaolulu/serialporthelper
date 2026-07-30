[CmdletBinding()]
param(
    [string]$Subject = 'CN=laolaolulu',
    [string]$OutputDirectory = '',
    [string]$PfxPath = '',
    [Security.SecureString]$PfxPassword,
    [switch]$ForceNew,
    [switch]$RemoveSuperseded
)

$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = $PSScriptRoot
}
$RepositoryRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($PfxPath)) {
    $PfxPath = Join-Path $PSScriptRoot 'com-monitor-test.pfx'
}

$Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this script from an elevated PowerShell window.'
}

New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$CertificatePath = Join-Path $OutputDirectory 'com-monitor-test.cer'
$ThumbprintPath = Join-Path $OutputDirectory 'com-monitor-test-thumbprint.txt'
$PreviousThumbprint = if (Test-Path -LiteralPath $ThumbprintPath) {
    (Get-Content -LiteralPath $ThumbprintPath -Raw).Trim()
} else {
    ''
}

$Certificate = $null
if (-not $ForceNew) {
    $Certificate = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
        Where-Object {
            $_.Subject -eq $Subject -and
            $_.HasPrivateKey -and
            $_.NotAfter -gt (Get-Date).AddMonths(1)
        } |
        Sort-Object NotAfter -Descending |
        Select-Object -First 1
}

if (-not $Certificate) {
    $KeyExportPolicy = if ([string]::IsNullOrWhiteSpace($PfxPath)) {
        'NonExportable'
    } else {
        'Exportable'
    }
    $Certificate = New-SelfSignedCertificate `
        -Type CodeSigningCert `
        -Subject $Subject `
        -FriendlyName 'laolaolulu.serialport driver test signing' `
        -CertStoreLocation 'Cert:\CurrentUser\My' `
        -KeyAlgorithm RSA `
        -KeyLength 3072 `
        -HashAlgorithm SHA256 `
        -KeyExportPolicy $KeyExportPolicy `
        -NotAfter (Get-Date).AddYears(5)
}

Export-Certificate -Cert $Certificate -FilePath $CertificatePath -Force | Out-Null
Set-Content -Path $ThumbprintPath -Value $Certificate.Thumbprint -Encoding Ascii

if (-not [string]::IsNullOrWhiteSpace($PfxPath)) {
    $PfxPath = [IO.Path]::GetFullPath($PfxPath)
    $RepositoryPrefix = $RepositoryRoot.TrimEnd('\') + '\'
    $FixedTestPfx =
        [IO.Path]::GetFullPath(
            (Join-Path $PSScriptRoot 'com-monitor-test.pfx'))
    if ($PfxPath.StartsWith(
            $RepositoryPrefix,
            [StringComparison]::OrdinalIgnoreCase) -and
        -not $PfxPath.Equals(
            $FixedTestPfx,
            [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Only installer\com-monitor-test.pfx may be stored inside the source repository.'
    }
    if ($null -eq $PfxPassword) {
        if (-not [string]::IsNullOrWhiteSpace(
                $env:SERIAL_PORT_HELPER_PFX_PASSWORD)) {
            $PfxPassword = ConvertTo-SecureString `
                $env:SERIAL_PORT_HELPER_PFX_PASSWORD `
                -AsPlainText -Force
        } elseif (-not [Console]::IsInputRedirected) {
            $PfxPassword = Read-Host 'New PFX password' -AsSecureString
        } else {
            throw 'Provide -PfxPassword or the SERIAL_PORT_HELPER_PFX_PASSWORD environment variable.'
        }
    }
    $PfxDirectory = Split-Path -Parent $PfxPath
    New-Item -ItemType Directory -Path $PfxDirectory -Force | Out-Null
    Export-PfxCertificate -Cert $Certificate -FilePath $PfxPath `
        -Password $PfxPassword -Force | Out-Null
}

foreach ($Store in @(
        'Cert:\LocalMachine\Root',
        'Cert:\LocalMachine\TrustedPublisher'
    )) {
    $AlreadyTrusted = Get-ChildItem $Store |
        Where-Object { $_.Thumbprint -eq $Certificate.Thumbprint }
    if (-not $AlreadyTrusted) {
        Import-Certificate -FilePath $CertificatePath -CertStoreLocation $Store |
            Out-Null
    }
}

if ($RemoveSuperseded -and
    -not [string]::IsNullOrWhiteSpace($PreviousThumbprint) -and
    $PreviousThumbprint -ne $Certificate.Thumbprint) {
    foreach ($Store in @(
            'Cert:\CurrentUser\My',
            'Cert:\LocalMachine\Root',
            'Cert:\LocalMachine\TrustedPublisher'
        )) {
        Get-ChildItem $Store |
            Where-Object Thumbprint -eq $PreviousThumbprint |
            Remove-Item -Force
    }
    Write-Host "Removed superseded certificate: $PreviousThumbprint"
}

Write-Host "Certificate: $CertificatePath"
Write-Host "Thumbprint:  $($Certificate.Thumbprint)"
Write-Host 'Private key: Cert:\CurrentUser\My'
if (-not [string]::IsNullOrWhiteSpace($PfxPath)) {
    Write-Host "Private PFX: $PfxPath"
}

$InstallerCertificate =
    Join-Path $RepositoryRoot 'installer\driver-test.cer'
Copy-Item -LiteralPath $CertificatePath -Destination $InstallerCertificate -Force
Write-Host "Installer public certificate: $InstallerCertificate"
