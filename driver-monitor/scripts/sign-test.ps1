[CmdletBinding()]
param(
    [string]$Thumbprint = '',
    [string]$PackageDirectory = ''
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Thumbprint)) {
    $Thumbprint = $env:COM_MONITOR_TEST_CERT_THUMBPRINT
}
if ([string]::IsNullOrWhiteSpace($Thumbprint)) {
    $ThumbprintFile = Join-Path (Split-Path -Parent $ProjectRoot) `
        'driver-installer\com-monitor-test-thumbprint.txt'
    if (Test-Path $ThumbprintFile) {
        $Thumbprint = (Get-Content -Path $ThumbprintFile -Raw).Trim()
    }
}
if ([string]::IsNullOrWhiteSpace($Thumbprint) -or $Thumbprint -notmatch '^[0-9A-Fa-f ]+$') {
    throw 'Set COM_MONITOR_TEST_CERT_THUMBPRINT or create driver-installer\com-monitor-test-thumbprint.txt.'
}
if ([string]::IsNullOrWhiteSpace($PackageDirectory)) {
    $PackageDirectory = Join-Path (Split-Path -Parent $ProjectRoot) `
        'driver-installer\drivers\monitor'
}
$PackageDirectory = (Resolve-Path $PackageDirectory).Path
$CatalogPath = Join-Path $PackageDirectory 'com_monitor.cat'
if (-not (Test-Path $CatalogPath)) {
    throw "Catalog not found: $CatalogPath. Run cargo make first."
}

$NormalizedThumbprint = $Thumbprint.Replace(' ', '').ToUpperInvariant()
$Certificate = Get-ChildItem -Path Cert:\CurrentUser\My, Cert:\LocalMachine\My `
    -ErrorAction SilentlyContinue |
    Where-Object { $_.Thumbprint -eq $NormalizedThumbprint } |
    Select-Object -First 1
if (-not $Certificate) {
    $CertificateScript = Join-Path (Split-Path -Parent $ProjectRoot) `
        'driver-installer\create-test-certificate.ps1'
    throw "Certificate $NormalizedThumbprint was not found in CurrentUser/My or LocalMachine/My. Run '$CertificateScript -ForceNew' from an elevated PowerShell window, then retry cargo make sign-test."
}
if (-not $Certificate.HasPrivateKey) {
    throw 'The selected certificate does not have an accessible private key.'
}

$KitsBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$SignTool = Get-ChildItem -Path $KitsBin -Recurse -Filter 'signtool.exe' |
    Where-Object { $_.Directory.Name -eq 'x64' } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName
if (-not $SignTool) {
    throw 'signtool.exe was not found in the Windows Driver Kit.'
}

& $SignTool sign /v /fd SHA256 /sha1 $NormalizedThumbprint $CatalogPath
if ($LASTEXITCODE -ne 0) {
    throw "SignTool failed with exit code $LASTEXITCODE."
}

Write-Host "Test-signed catalog: $CatalogPath"
