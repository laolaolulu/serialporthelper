[CmdletBinding()]
param(
    [string]$PfxPath = '',
    [string]$PfxPassword = 'REDACTED'
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($PfxPath)) {
    $PfxPath = Join-Path (Split-Path -Parent $ProjectRoot) `
        'installer\com-monitor-test.pfx'
}
if (-not (Test-Path -LiteralPath $PfxPath -PathType Leaf)) {
    $CertificateScript = Join-Path (Split-Path -Parent $ProjectRoot) `
        'installer\create-test-certificate.ps1'
    throw "Private key not found: $PfxPath. Run '$CertificateScript -ForceNew' from an elevated PowerShell window, then retry cargo make sign-test."
}
$PfxPath = (Resolve-Path -LiteralPath $PfxPath).Path

$InstallerRoot = Join-Path (Split-Path -Parent $ProjectRoot) 'installer'
$CatalogPaths = @(
    (Join-Path $InstallerRoot 'com_monitor.cat')
    (Join-Path $InstallerRoot 'com_virtual_bus.cat')
    (Join-Path $InstallerRoot 'com_virtual_port.cat')
)

$SignTool = Get-ChildItem (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin') `
    -Recurse -Filter signtool.exe |
    Where-Object { $_.Directory.Name -eq 'x64' } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName
if (-not $SignTool) {
    throw 'signtool.exe was not found in the Windows Driver Kit.'
}
foreach ($CatalogPath in $CatalogPaths) {
    if (-not (Test-Path -LiteralPath $CatalogPath -PathType Leaf)) {
        throw "Catalog not found: $CatalogPath"
    }
    & $SignTool sign /v /fd SHA256 /f $PfxPath /p $PfxPassword $CatalogPath
    if ($LASTEXITCODE -ne 0) {
        throw "SignTool failed for $CatalogPath."
    }
}

Write-Host 'Test-signed all three driver catalogs.'
