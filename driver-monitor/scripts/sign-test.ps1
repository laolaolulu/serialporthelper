[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^[0-9A-Fa-f ]+$')]
    [string]$Thumbprint,
    [string]$PackageDirectory = ''
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($PackageDirectory)) {
    $PackageDirectory = Join-Path $ProjectRoot `
        'target\x86_64-pc-windows-msvc\release\package'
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
    throw "Certificate $NormalizedThumbprint was not found in CurrentUser/My or LocalMachine/My."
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
