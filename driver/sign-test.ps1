[CmdletBinding(DefaultParameterSetName = 'Pfx')]
param(
    [Parameter(ParameterSetName = 'Pfx')]
    [string]$PfxPath = '',
    [Parameter(ParameterSetName = 'Pfx')]
    [Security.SecureString]$PfxPassword,
    [Parameter(Mandatory, ParameterSetName = 'Store')]
    [string]$Thumbprint
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'wdk-tools.ps1')

$InstallerRoot = Join-Path (Split-Path -Parent $PSScriptRoot) 'installer'
$Catalogs = @('com_tool.cat', 'com_virtual.cat') |
    ForEach-Object { Join-Path $InstallerRoot $_ }
foreach ($Catalog in $Catalogs) {
    if (-not (Test-Path -LiteralPath $Catalog -PathType Leaf)) {
        throw "Catalog not found: $Catalog"
    }
}

$SignTool = Find-WdkTool signtool.exe
$SignArguments = @('sign', '/v', '/fd', 'SHA256')
$PasswordBuffer = [IntPtr]::Zero
try {
    if ($PSCmdlet.ParameterSetName -eq 'Store') {
        # 证书库模式只接受确实包含私钥的当前用户证书。
        $Thumbprint = $Thumbprint -replace '\s', ''
        $Certificate = Get-ChildItem Cert:\CurrentUser\My |
            Where-Object {
                $_.Thumbprint -eq $Thumbprint -and $_.HasPrivateKey
            } |
            Select-Object -First 1
        if (-not $Certificate) {
            throw "Private key not found for certificate $Thumbprint in Cert:\CurrentUser\My."
        }
        $SignArguments += @('/s', 'My', '/sha1', $Thumbprint)
    }
    else {
        # PFX 模式默认使用仓库固定测试证书；密码不写入脚本或日志。
        if ([string]::IsNullOrWhiteSpace($PfxPath)) {
            $PfxPath = Join-Path $InstallerRoot 'com-monitor-test.pfx'
        }
        $PfxPath = (Resolve-Path -LiteralPath $PfxPath).Path
        if ($null -eq $PfxPassword) {
            if (-not [string]::IsNullOrWhiteSpace(
                    $env:SERIAL_PORT_HELPER_PFX_PASSWORD)) {
                $PfxPassword = ConvertTo-SecureString `
                    $env:SERIAL_PORT_HELPER_PFX_PASSWORD -AsPlainText -Force
            }
            elseif (-not [Console]::IsInputRedirected) {
                $PfxPassword = Read-Host 'PFX password' -AsSecureString
            }
            else {
                throw 'Provide -PfxPassword or SERIAL_PORT_HELPER_PFX_PASSWORD.'
            }
        }

        # SignTool 只接受明文命令行参数，因此仅在调用期间临时展开 SecureString。
        $PasswordBuffer =
            [Runtime.InteropServices.Marshal]::SecureStringToBSTR($PfxPassword)
        $Password = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($PasswordBuffer)
        $SignArguments += @('/f', $PfxPath, '/p', $Password)
    }

    foreach ($Catalog in $Catalogs) {
        Invoke-NativeTool $SignTool ($SignArguments + $Catalog) "SignTool for $Catalog"
    }
}
finally {
    # 无论签名成功与否，都立即擦除保存 PFX 密码的非托管缓冲区。
    if ($PasswordBuffer -ne [IntPtr]::Zero) {
        [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($PasswordBuffer)
    }
    $SignArguments = $null
    $Password = $null
    $PfxPassword = $null
}

Write-Host 'Test-signed both driver catalogs.'
