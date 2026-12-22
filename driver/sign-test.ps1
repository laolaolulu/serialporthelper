# 脚本职责：执行 driver\sign-test.ps1 对应的驱动构建、安装、卸载或设备维护流程。

[CmdletBinding()]
param()

# 变量 $ErrorActionPreference：保存当前处理步骤所需的中间值。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'wdk-tools.ps1')

# 与 windows-drivers-rs 保持一致：证书保存在当前用户的专用测试证书库中。
# 变量 $CertificateStore：保存当前处理步骤所需的中间值。
$CertificateStore = 'WDRTestCertStore'
# 变量 $CertificateName：保存名称、路径或文本配置值。
$CertificateName = 'WDRLocalTestCert'
# 变量 $InstallerRoot：保存当前处理步骤所需的中间值。
$InstallerRoot = Join-Path (Split-Path -Parent $PSScriptRoot) 'installer'
# 变量 $CertificatePath：保存名称、路径或文本配置值。
$CertificatePath = Join-Path $InstallerRoot 'WDRLocalTestCert.cer'

# 变量 $CertMgr：保存当前处理步骤所需的中间值。
$CertMgr = Find-WdkTool certmgr.exe
# 变量 $MakeCert：保存当前处理步骤所需的中间值。
$MakeCert = Find-WdkTool makecert.exe
# 变量 $SignTool：保存当前处理步骤所需的中间值。
$SignTool = Find-WdkTool signtool.exe
# 变量 $Inf2Cat：保存当前处理步骤所需的中间值。
$Inf2Cat = Find-WdkTool Inf2Cat.exe @('x64', 'x86')

# CertMgr returns -1 for a missing store on first use.
$LookupResult = 1
if (Test-Path "Cert:\CurrentUser\$CertificateStore") {
    & $CertMgr -put -s $CertificateStore -c -n $CertificateName $CertificatePath
    $LookupResult = $LASTEXITCODE
}
if ($LookupResult -eq 1) {
    Invoke-NativeTool $MakeCert @(
        '-r', '-pe', '-a', 'SHA256',
        '-eku', '1.3.6.1.5.5.7.3.3',
        '-ss', $CertificateStore,
        '-n', "CN=$CertificateName",
        $CertificatePath
    ) 'automatic test certificate generation'
}
elseif ($LookupResult -ne 0) {
    throw "Certificate lookup failed with exit code $LookupResult."
}

# 先构建并验证 SYS/INF；CAT 必须等 SYS 签名后再生成，才能记录最终文件哈希。
& (Join-Path $PSScriptRoot 'build.ps1') -SkipInf2Cat

# 先签驱动二进制，再为最终文件生成目录。
foreach ($DriverName in @('com_tool.sys', 'com_virtual.sys')) {
    # 变量 $Driver：保存当前处理步骤所需的中间值。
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
    # 变量 $Catalog：保存当前处理步骤所需的中间值。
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
