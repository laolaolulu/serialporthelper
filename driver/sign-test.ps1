[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'wdk-tools.ps1')

# 先构建并验证 SYS/INF；CAT 必须等 SYS 签名后再生成，才能记录最终文件哈希。
& (Join-Path $PSScriptRoot 'build.ps1') -SkipInf2Cat

# 与 windows-drivers-rs 保持一致：证书保存在当前用户的专用测试证书库中。
$CertificateStore = 'WDRTestCertStore'
$CertificateName = 'WDRLocalTestCert'
$InstallerRoot = Join-Path (Split-Path -Parent $PSScriptRoot) 'installer'
$CertificatePath = Join-Path $InstallerRoot 'WDRLocalTestCert.cer'

$CertMgr = Find-WdkTool certmgr.exe
$MakeCert = Find-WdkTool makecert.exe
$SignTool = Find-WdkTool signtool.exe
$Inf2Cat = Find-WdkTool Inf2Cat.exe @('x64', 'x86')

# certmgr 找到证书时会同时导出公钥；返回 1 表示证书不存在，需要自动创建。
& $CertMgr -put -s $CertificateStore -c -n $CertificateName $CertificatePath
if ($LASTEXITCODE -eq 1) {
    Invoke-NativeTool $MakeCert @(
        '-r', '-pe', '-a', 'SHA256',
        '-eku', '1.3.6.1.5.5.7.3.3',
        '-ss', $CertificateStore,
        '-n', "CN=$CertificateName",
        $CertificatePath
    ) 'automatic test certificate generation'
}
elseif ($LASTEXITCODE -ne 0) {
    throw "Certificate lookup failed with exit code $LASTEXITCODE."
}

# 先签驱动二进制，再为最终文件生成目录。
foreach ($DriverName in @('com_tool.sys', 'com_virtual.sys')) {
    $Driver = Join-Path $InstallerRoot $DriverName
    Invoke-NativeTool $SignTool @(
        'sign', '/v', '/fd', 'SHA256',
        '/s', $CertificateStore, '/n', $CertificateName,
        $Driver
    ) "SignTool for $DriverName"
}
Invoke-NativeTool $Inf2Cat @(
    "/driver:$InstallerRoot", '/os:10_X64'
) 'Inf2Cat'

# 两个目录文件使用同一证书，安装器只需导入一份公共证书。
foreach ($CatalogName in @('com_tool.cat', 'com_virtual.cat')) {
    $Catalog = Join-Path $InstallerRoot $CatalogName
    if (-not (Test-Path -LiteralPath $Catalog -PathType Leaf)) {
        throw "Catalog not found: $Catalog"
    }
    Invoke-NativeTool $SignTool @(
        'sign', '/v', '/fd', 'SHA256',
        '/s', $CertificateStore, '/n', $CertificateName,
        $Catalog
    ) "SignTool for $CatalogName"
}

Write-Host "Test-signed both driver packages with $CertificateName."
