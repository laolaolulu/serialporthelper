[CmdletBinding()]
param(
    [string]$Thumbprint = '',
    [string]$PackageDirectory = ''
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Thumbprint)) {
    $Thumbprint = $env:COM_VIRTUAL_TEST_CERT_THUMBPRINT
}
if ([string]::IsNullOrWhiteSpace($Thumbprint)) {
    $ThumbprintFile = Join-Path (Split-Path -Parent $ProjectRoot) `
        'driver-installer\com-monitor-test-thumbprint.txt'
    if (Test-Path $ThumbprintFile) {
        $Thumbprint = (Get-Content -Raw $ThumbprintFile).Trim()
    }
}
if ([string]::IsNullOrWhiteSpace($Thumbprint) -or $Thumbprint -notmatch '^[0-9A-Fa-f ]+$') {
    throw 'Set COM_VIRTUAL_TEST_CERT_THUMBPRINT or create the shared driver-installer thumbprint file.'
}
if ([string]::IsNullOrWhiteSpace($PackageDirectory)) {
    $PackageDirectory = Join-Path (Split-Path -Parent $ProjectRoot) `
        'driver-installer\drivers\virtual'
}
$PackageDirectory = (Resolve-Path $PackageDirectory).Path
$Normalized = $Thumbprint.Replace(' ', '').ToUpperInvariant()
$Certificate = Get-ChildItem Cert:\CurrentUser\My, Cert:\LocalMachine\My `
    -ErrorAction SilentlyContinue |
    Where-Object { $_.Thumbprint -eq $Normalized -and $_.HasPrivateKey } |
    Select-Object -First 1
$PfxPath = Join-Path (Split-Path -Parent $ProjectRoot) `
    'driver-installer\com-monitor-test.pfx'
$PfxPassword = $env:COM_VIRTUAL_TEST_PFX_PASSWORD
if ([string]::IsNullOrWhiteSpace($PfxPassword)) {
    $PfxPassword = 'REDACTED'
}
if (-not $Certificate -and -not (Test-Path $PfxPath)) {
    throw "Certificate $Normalized was not found in a certificate store and the shared PFX is missing."
}
$SignTool = Get-ChildItem (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin') `
    -Recurse -Filter signtool.exe |
    Where-Object { $_.Directory.Name -eq 'x64' } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName
if (-not $SignTool) {
    throw 'signtool.exe was not found.'
}
foreach ($Catalog in @('com_virtual_bus.cat', 'com_virtual_port.cat')) {
    $CatalogPath = Join-Path $PackageDirectory $Catalog
    if (-not (Test-Path $CatalogPath)) {
        throw "Catalog not found: $CatalogPath"
    }
    if ($Certificate) {
        & $SignTool sign /v /fd SHA256 /sha1 $Normalized $CatalogPath
    }
    else {
        & $SignTool sign /v /fd SHA256 /f $PfxPath /p $PfxPassword $CatalogPath
    }
    if ($LASTEXITCODE -ne 0) {
        throw "SignTool failed for $Catalog."
    }
}
