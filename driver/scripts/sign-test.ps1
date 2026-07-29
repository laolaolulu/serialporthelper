[CmdletBinding()]
param(
    [string]$PfxPath = '',
    [Security.SecureString]$PfxPassword,
    [string]$Thumbprint = ''
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
$RepositoryRoot = Split-Path -Parent $ProjectRoot
$InstallerRoot = Join-Path $RepositoryRoot 'installer'
if ([string]::IsNullOrWhiteSpace($PfxPath) -and
    [string]::IsNullOrWhiteSpace($Thumbprint)) {
    $PfxPath = Join-Path $InstallerRoot 'com-monitor-test.pfx'
}
$CatalogPaths = @(
    (Join-Path $InstallerRoot 'com_tool.cat')
    (Join-Path $InstallerRoot 'com_virtual.cat')
)

$SignTool = Get-ChildItem (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin') `
    -Recurse -Filter signtool.exe |
    Where-Object { $_.Directory.Name -eq 'x64' } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName
if (-not $SignTool) {
    throw 'signtool.exe was not found in the Windows Driver Kit.'
}

$SignArguments = @('sign', '/v', '/fd', 'SHA256')
$PlainPassword = $null
$PasswordBuffer = [IntPtr]::Zero
try {
    if (-not [string]::IsNullOrWhiteSpace($PfxPath)) {
        $PfxPath = (Resolve-Path -LiteralPath $PfxPath).Path
        if ($null -eq $PfxPassword) {
            if (-not [string]::IsNullOrWhiteSpace(
                    $env:SERIAL_PORT_HELPER_PFX_PASSWORD)) {
                $PfxPassword = ConvertTo-SecureString `
                    $env:SERIAL_PORT_HELPER_PFX_PASSWORD `
                    -AsPlainText -Force
            } elseif (-not [Console]::IsInputRedirected) {
                $PfxPassword = Read-Host `
                    'PFX password' -AsSecureString
            } else {
                throw 'Provide -PfxPassword or the SERIAL_PORT_HELPER_PFX_PASSWORD environment variable.'
            }
        }
        $PasswordBuffer =
            [Runtime.InteropServices.Marshal]::SecureStringToBSTR(
                $PfxPassword)
        $PlainPassword =
            [Runtime.InteropServices.Marshal]::PtrToStringBSTR(
                $PasswordBuffer)
        $SignArguments += @('/f', $PfxPath, '/p', $PlainPassword)
    } else {
        if ([string]::IsNullOrWhiteSpace($Thumbprint)) {
            $ThumbprintPath =
                Join-Path $InstallerRoot 'com-monitor-test-thumbprint.txt'
            if (-not (Test-Path -LiteralPath $ThumbprintPath -PathType Leaf)) {
                throw "Test certificate thumbprint not found: $ThumbprintPath"
            }
            $Thumbprint =
                (Get-Content -LiteralPath $ThumbprintPath -Raw).Trim()
        }
        $Thumbprint = $Thumbprint -replace '\s', ''
        $Certificate = Get-ChildItem Cert:\CurrentUser\My |
            Where-Object {
                $_.Thumbprint -eq $Thumbprint -and
                $_.HasPrivateKey
            } |
            Select-Object -First 1
        if (-not $Certificate) {
            $CertificateScript =
                Join-Path $InstallerRoot 'create-test-certificate.ps1'
            throw "The test signing private key is not available in Cert:\CurrentUser\My. Run '$CertificateScript -ForceNew' from an elevated PowerShell window."
        }
        $SignArguments += @('/s', 'My', '/sha1', $Thumbprint)
    }

    foreach ($CatalogPath in $CatalogPaths) {
        if (-not (Test-Path -LiteralPath $CatalogPath -PathType Leaf)) {
            throw "Catalog not found: $CatalogPath"
        }
        & $SignTool @SignArguments $CatalogPath
        if ($LASTEXITCODE -ne 0) {
            throw "SignTool failed for $CatalogPath."
        }
    }
} finally {
    $PlainPassword = $null
    $SignArguments = $null
    $PfxPassword = $null
    if ($PasswordBuffer -ne [IntPtr]::Zero) {
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($PasswordBuffer)
    }
}

Write-Host 'Test-signed both driver catalogs.'
