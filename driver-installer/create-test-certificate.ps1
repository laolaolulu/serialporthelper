[CmdletBinding()]
param(
    [string]$Subject = 'CN=laolaolulu',
    [string]$OutputDirectory = '',
    [string]$PfxPassword = 'REDACTED',
    [switch]$ForceNew
)

$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = $PSScriptRoot
}
$RepositoryRoot = Split-Path -Parent $PSScriptRoot

$Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run this script from an elevated PowerShell window.'
}

New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$CertificatePath = Join-Path $OutputDirectory 'com-monitor-test.cer'
$PfxPath = Join-Path $OutputDirectory 'com-monitor-test.pfx'
$ThumbprintPath = Join-Path $OutputDirectory 'com-monitor-test-thumbprint.txt'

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
    $Certificate = New-SelfSignedCertificate `
        -Type CodeSigningCert `
        -Subject $Subject `
        -FriendlyName 'laolaolulu com-monitor driver test signing' `
        -CertStoreLocation 'Cert:\CurrentUser\My' `
        -KeyAlgorithm RSA `
        -KeyLength 3072 `
        -HashAlgorithm SHA256 `
        -KeyExportPolicy Exportable `
        -NotAfter (Get-Date).AddYears(5)
}

Export-Certificate -Cert $Certificate -FilePath $CertificatePath -Force | Out-Null
$SecurePfxPassword = ConvertTo-SecureString -String $PfxPassword -AsPlainText -Force
Export-PfxCertificate -Cert $Certificate -FilePath $PfxPath `
    -Password $SecurePfxPassword -Force | Out-Null
Set-Content -Path $ThumbprintPath -Value $Certificate.Thumbprint -Encoding Ascii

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

Write-Host "Certificate: $CertificatePath"
Write-Host "Private PFX: $PfxPath"
Write-Host "Thumbprint:  $($Certificate.Thumbprint)"
Write-Host 'Private key: Cert:\CurrentUser\My'

$InstallerCertificate =
    Join-Path $RepositoryRoot 'driver-installer\driver-test.cer'
Copy-Item -LiteralPath $CertificatePath -Destination $InstallerCertificate -Force
Write-Host "Installer public certificate: $InstallerCertificate"
