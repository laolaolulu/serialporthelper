# 脚本职责：执行 driver\wdk-tools.ps1 对应的驱动构建、安装、卸载或设备维护流程。

# 查找指定名称和架构的最新 WDK 工具。
# 函数 Find-WdkTool：查询并返回对应状态或标识值。
# Also support the per-user NuGet packages without changing the machine PATH.
$Packages = Join-Path $env:USERPROFILE '.nuget\wdk-packages'
if (Test-Path $Packages) {
    if (!$env:LIBCLANG_PATH) {
        $Clang = Get-Item "$Packages\libclang.runtime.win-x64.*\runtimes\win-x64\native\libclang.dll" -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        if ($Clang) { $env:LIBCLANG_PATH = $Clang.DirectoryName }
    }
    if (!$env:WDKContentRoot) {
        $Kit = Get-Item "$Packages\Microsoft.Windows.WDK.x64.10.0.26100.*\c" -ErrorAction SilentlyContinue |
            Sort-Object FullName -Descending | Select-Object -First 1
        if ($Kit) { $env:WDKContentRoot = $Kit.FullName }
    }
}

function Find-WdkTool {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [string[]]$Architecture = @('x64')
    )

    # 变量 $WindowsKits：保存当前处理步骤所需的中间值。
    $WindowsKits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10'
    # 变量 $Tool：保存当前处理步骤所需的中间值。
    $Roots = @($WindowsKits, $env:WindowsSdkBinPath) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }
    $Roots = @($Roots)
    if ($env:WDKContentRoot) { $Roots += $env:WDKContentRoot }
    $Tool = Get-ChildItem -Path $Roots -Recurse -Filter $Name -File |
        Where-Object { $_.Directory.Name -in $Architecture } |
        Sort-Object FullName -Descending |
        Select-Object -First 1 -ExpandProperty FullName
    if (-not $Tool) {
        throw "$Name was not found in the Windows Driver Kit."
    }
    $Tool
}

# 执行外部程序，并把非零退出码统一转换为 PowerShell 异常。
# 函数 Invoke-NativeTool：封装对应处理步骤，并集中管理其状态与错误边界。
function Invoke-NativeTool {
    param(
        [Parameter(Mandatory)]
        [string]$FilePath,
        [Parameter(Mandatory)]
        [object[]]$ArgumentList,
        [Parameter(Mandatory)]
        [string]$Description
    )

    & $FilePath @ArgumentList
    if ($LASTEXITCODE -ne 0) {
        throw "$Description failed with exit code $LASTEXITCODE."
    }
}
