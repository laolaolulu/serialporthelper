# 脚本职责：执行 installer\prepare-sdk-assets.ps1 对应的驱动构建、安装、卸载或设备维护流程。

[CmdletBinding()]
param([string]$RepositoryRoot)

# 变量 $ErrorActionPreference：保存当前处理步骤所需的中间值。
$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($RepositoryRoot)) {
    # 变量 $RepositoryRoot：保存当前处理步骤所需的中间值。
    $RepositoryRoot = Split-Path $PSScriptRoot -Parent
}
# 变量 $RepositoryRoot：保存当前处理步骤所需的中间值。
$RepositoryRoot = (Resolve-Path $RepositoryRoot).Path
# 变量 $PackageRoot：保存当前处理步骤所需的中间值。
$PackageRoot = Join-Path $RepositoryRoot 'installer'
# 变量 $Destinations：保存当前处理步骤所需的中间值。
$Destinations = @(
    (Join-Path $RepositoryRoot 'sdk-net\DriverAssets'),
    (Join-Path $RepositoryRoot 'sdk-rust\assets')
)
# 变量 $RelativeFiles：保存当前处理步骤所需的中间值。
$RelativeFiles = @(
    'install.ps1',
    'uninstall.ps1',
    'restart-ports.ps1',
    'WDRLocalTestCert.cer',
    'com_tool.inf',
    'com_tool.sys',
    'com_tool.cat',
    'com_virtual.inf',
    'com_virtual.sys',
    'com_virtual.cat'
)
# 变量 $ObsoleteFiles：保存当前处理步骤所需的中间值。
$ObsoleteFiles = @(
    'driver-test.cer',
    'com_monitor.inf', 'com_monitor.sys', 'com_monitor.cat',
    'com_virtual_bus.inf', 'com_virtual_bus.cat',
    'com_virtual_port.inf', 'com_virtual_port.sys', 'com_virtual_port.cat'
)

foreach ($Relative in $RelativeFiles) {
    # 变量 $Source：保存当前处理步骤所需的中间值。
    $Source = Join-Path $PackageRoot $Relative
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) {
        throw "Required unified SDK asset is missing: $Source"
    }
}

# 变量 $Catalogs：保存当前处理步骤所需的中间值。
$Catalogs = $RelativeFiles |
    Where-Object { $_ -like '*.cat' } |
    ForEach-Object { Join-Path $PackageRoot $_ }
# 变量 $Signatures：保存当前处理步骤所需的中间值。
$Signatures = @($Catalogs | ForEach-Object {
        Get-AuthenticodeSignature -LiteralPath $_
    })
if ($Signatures | Where-Object { -not $_.SignerCertificate }) {
    throw 'Every embedded driver catalog must be signed.'
}
# 变量 $Thumbprints：保存当前处理步骤所需的中间值。
$Thumbprints = @(
    $Signatures.SignerCertificate.Thumbprint | Sort-Object -Unique)
if ($Thumbprints.Count -ne 1) {
    throw 'Embedded driver catalogs do not share one signer.'
}
# 变量 $Certificate：保存当前处理步骤所需的中间值。
$Certificate =
    [Security.Cryptography.X509Certificates.X509Certificate2]::new(
        (Join-Path $PackageRoot 'WDRLocalTestCert.cer'))
if ($Certificate.Thumbprint -ne $Thumbprints[0]) {
    throw 'WDRLocalTestCert.cer does not match the embedded catalog signer.'
}

foreach ($Destination in $Destinations) {
    New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    if (Get-ChildItem -LiteralPath $Destination -Recurse -Filter '*.pfx' `
            -ErrorAction SilentlyContinue) {
        throw "SDK asset directory contains forbidden private-key material: $Destination"
    }
    foreach ($Relative in $ObsoleteFiles) {
        Remove-Item -LiteralPath (Join-Path $Destination $Relative) -Force `
            -ErrorAction SilentlyContinue
    }
    foreach ($Relative in $RelativeFiles) {
        # 变量 $Source：保存当前处理步骤所需的中间值。
        $Source = Join-Path $PackageRoot $Relative
        # 变量 $Target：保存当前处理步骤所需的中间值。
        $Target = Join-Path $Destination $Relative
        # 变量 $TargetDirectory：保存当前处理步骤所需的中间值。
        $TargetDirectory = Split-Path -Parent $Target
        New-Item -ItemType Directory -Path $TargetDirectory -Force |
            Out-Null
        Copy-Item -LiteralPath $Source -Destination $Target -Force
    }
}

Write-Host 'Prepared unified laolaolulu.serialport SDK driver assets.'
