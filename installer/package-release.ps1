# 脚本职责：执行 installer\package-release.ps1 对应的驱动构建、安装、卸载或设备维护流程。

[CmdletBinding()]
param(
    [string]$RepositoryRoot = '',
    [string]$OutputPath = ''
)

# 变量 $ErrorActionPreference：保存当前处理步骤所需的中间值。
$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($RepositoryRoot)) {
    # 变量 $RepositoryRoot：保存当前处理步骤所需的中间值。
    $RepositoryRoot = Split-Path $PSScriptRoot -Parent
}
# 变量 $RepositoryRoot：保存当前处理步骤所需的中间值。
$RepositoryRoot = (Resolve-Path -LiteralPath $RepositoryRoot).Path
# 变量 $PackageRoot：保存当前处理步骤所需的中间值。
$PackageRoot = Join-Path $RepositoryRoot 'installer'
if ([string]::IsNullOrWhiteSpace($OutputPath)) {
    # 变量 $OutputPath：保存名称、路径或文本配置值。
    $OutputPath =
        Join-Path $RepositoryRoot 'artifacts\com-tool-windows-x64.zip'
}
# 变量 $OutputPath：保存名称、路径或文本配置值。
$OutputPath = [IO.Path]::GetFullPath($OutputPath)

# 变量 $RelativeFiles：保存当前处理步骤所需的中间值。
$RelativeFiles = @(
    'com_tool.inf', 'com_tool.sys', 'com_tool.cat',
    'com_virtual.inf', 'com_virtual.sys', 'com_virtual.cat',
    'WDRLocalTestCert.cer',
    'install.cmd', 'install.ps1',
    'uninstall.cmd', 'uninstall.ps1',
    'restart-ports.ps1',
    'README.md'
)
foreach ($Relative in $RelativeFiles) {
    # 变量 $Source：保存当前处理步骤所需的中间值。
    $Source = Join-Path $PackageRoot $Relative
    if (-not (Test-Path -LiteralPath $Source -PathType Leaf)) {
        throw "Required release file is missing: $Source"
    }
}

# 变量 $Catalogs：保存当前处理步骤所需的中间值。
$Catalogs = @(
    (Join-Path $PackageRoot 'com_tool.cat'),
    (Join-Path $PackageRoot 'com_virtual.cat')
)
# 变量 $Signatures：保存当前处理步骤所需的中间值。
$Signatures = @($Catalogs | ForEach-Object {
        Get-AuthenticodeSignature -LiteralPath $_
    })
if ($Signatures.Count -ne 2 -or
    ($Signatures | Where-Object { -not $_.SignerCertificate })) {
    throw 'Both driver catalogs must be signed before packaging.'
}
# 变量 $Thumbprints：保存当前处理步骤所需的中间值。
$Thumbprints = @(
    $Signatures.SignerCertificate.Thumbprint | Sort-Object -Unique)
if ($Thumbprints.Count -ne 1) {
    throw 'The driver catalogs must share one signer.'
}
# 变量 $Certificate：保存当前处理步骤所需的中间值。
$Certificate =
    [Security.Cryptography.X509Certificates.X509Certificate2]::new(
        (Join-Path $PackageRoot 'WDRLocalTestCert.cer'))
if ($Certificate.Thumbprint -ne $Thumbprints[0]) {
    throw 'WDRLocalTestCert.cer does not match the catalog signer.'
}

# 变量 $StagingParent：保存当前处理步骤所需的中间值。
$StagingParent = Join-Path ([IO.Path]::GetTempPath()) (
    'com-tool-package-' + [Guid]::NewGuid().ToString('N'))
# 变量 $StagingRoot：保存当前处理步骤所需的中间值。
$StagingRoot = Join-Path $StagingParent 'com-tool'
try {
    New-Item -ItemType Directory -Path $StagingRoot -Force | Out-Null
    foreach ($Relative in $RelativeFiles) {
        # 变量 $Target：保存当前处理步骤所需的中间值。
        $Target = Join-Path $StagingRoot $Relative
        New-Item -ItemType Directory -Path (Split-Path -Parent $Target) `
            -Force | Out-Null
        Copy-Item -LiteralPath (Join-Path $PackageRoot $Relative) `
            -Destination $Target -Force
    }
    if (Get-ChildItem -LiteralPath $StagingRoot -Recurse -Filter '*.pfx') {
        throw 'Release staging unexpectedly contains private-key material.'
    }

    # 变量 $OutputDirectory：保存当前处理步骤所需的中间值。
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
