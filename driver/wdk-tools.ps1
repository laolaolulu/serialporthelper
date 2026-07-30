# 查找指定名称和架构的最新 WDK 工具。
function Find-WdkTool {
    param(
        [Parameter(Mandatory)]
        [string]$Name,
        [string[]]$Architecture = @('x64')
    )

    $WindowsKits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10'
    $Tool = Get-ChildItem -Path $WindowsKits -Recurse -Filter $Name -File |
        Where-Object { $_.Directory.Name -in $Architecture } |
        Sort-Object FullName -Descending |
        Select-Object -First 1 -ExpandProperty FullName
    if (-not $Tool) {
        throw "$Name was not found in the Windows Driver Kit."
    }
    $Tool
}

# 执行外部程序，并把非零退出码统一转换为 PowerShell 异常。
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
