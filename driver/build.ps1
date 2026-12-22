# 脚本职责：执行 driver\build.ps1 对应的驱动构建、安装、卸载或设备维护流程。

[CmdletBinding()]
param(
    [ValidateSet('debug', 'release')]
    [string]$Configuration = 'release',
    [switch]$CheckOnly,
    [switch]$SkipInfVerif,
    [switch]$SkipInf2Cat
)

# 变量 $ErrorActionPreference：保存当前处理步骤所需的中间值。
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'wdk-tools.ps1')

# 变量 $Target：保存当前处理步骤所需的中间值。
$Target = 'x86_64-pc-windows-msvc'
# 变量 $RepositoryRoot：保存当前处理步骤所需的中间值。
$RepositoryRoot = Split-Path -Parent $PSScriptRoot
# 变量 $InstallerRoot：保存当前处理步骤所需的中间值。
$InstallerRoot = Join-Path $RepositoryRoot 'installer'

# bindgen 需要 libclang；优先使用调用方显式配置的目录。
if ([string]::IsNullOrWhiteSpace($env:LIBCLANG_PATH) -or
    -not (Test-Path (Join-Path $env:LIBCLANG_PATH 'libclang.dll'))) {
    # 变量 $LibClang：保存当前处理步骤所需的中间值。
    $LibClang = @(
        (Join-Path $env:ProgramFiles 'LLVM\bin\libclang.dll')
        (Join-Path ${env:ProgramFiles(x86)} 'LLVM\bin\libclang.dll')
        (Join-Path $env:ProgramFiles 'Microsoft Visual Studio\18\Community\VC\Tools\Llvm\x64\bin\libclang.dll')
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $LibClang) {
        throw 'libclang.dll was not found. Install LLVM or set LIBCLANG_PATH.'
    }
    $env:LIBCLANG_PATH = Split-Path -Parent $LibClang
}

# CheckOnly 只做 Rust/WDK 编译检查；普通模式继续生成可安装驱动包。
# 变量 $CargoArguments：保存当前处理步骤所需的中间值。
$CargoArguments = @(
    $(if ($CheckOnly) { 'check' } else { 'build' })
    '--locked'
    '--workspace'
    '--target'
    $Target
)
if (-not $CheckOnly -and $Configuration -eq 'release') {
    $CargoArguments += '--release'
}

Push-Location $PSScriptRoot
try {
    Invoke-NativeTool cargo $CargoArguments "cargo $($CargoArguments[0])"
    if ($CheckOnly) {
        return
    }

    New-Item -ItemType Directory -Force $InstallerRoot | Out-Null
    # 变量 $BuildRoot：保存当前处理步骤所需的中间值。
    $BuildRoot = Join-Path $PSScriptRoot "target\$Target\$Configuration"

    # Rust cdylib 产物实际是内核驱动，打包时改为 Windows 需要的 .sys 扩展名。
    # 变量 $PackageFiles：保存当前处理步骤所需的中间值。
    $PackageFiles = @{
        (Join-Path $BuildRoot 'com_tool.dll')       = 'com_tool.sys'
        (Join-Path $BuildRoot 'com_virtual.dll')    = 'com_virtual.sys'
        (Join-Path $PSScriptRoot 'com_tool.inx')    = 'com_tool.inf'
        (Join-Path $PSScriptRoot 'com_virtual.inx') = 'com_virtual.inf'
    }
    foreach ($Source in $PackageFiles.Keys) {
        Copy-Item -Force $Source (Join-Path $InstallerRoot $PackageFiles[$Source])
    }

    # 变量 $InfNames：保存当前处理步骤所需的中间值。
    $InfNames = @('com_tool.inf', 'com_virtual.inf')
    # 变量 $StampInf：保存当前处理步骤所需的中间值。
    $StampInf = Find-WdkTool stampinf.exe
    # 变量 $DriverDate：保存当前处理步骤所需的中间值。
    $DriverDate = [DateTime]::UtcNow.ToString('MM/dd/yyyy')
    foreach ($InfName in $InfNames) {
        # 变量 $InfPath：保存名称、路径或文本配置值。
        $InfPath = Join-Path $InstallerRoot $InfName
        # 变量 $CatalogName：保存名称、路径或文本配置值。
        $CatalogName = [IO.Path]::ChangeExtension($InfName, '.cat')
        Invoke-NativeTool $StampInf @(
            '-f', $InfPath, '-d', $DriverDate, '-v', '*',
            '-a', 'amd64', '-c', $CatalogName, '-k', '1.25'
        ) "stampinf for $InfName"
    }

    if (-not $SkipInfVerif) {
        # 变量 $InfVerif：保存当前处理步骤所需的中间值。
        $InfVerif = Find-WdkTool infverif.exe
        foreach ($InfName in $InfNames) {
            Invoke-NativeTool $InfVerif @(
                '/v', '/w', (Join-Path $InstallerRoot $InfName)
            ) "InfVerif for $InfName"
        }
    }

    if (-not $SkipInf2Cat) {
        # 变量 $Inf2Cat：保存当前处理步骤所需的中间值。
        $Inf2Cat = Find-WdkTool Inf2Cat.exe @('x64', 'x86')
        Invoke-NativeTool $Inf2Cat @(
            "/driver:$InstallerRoot", '/os:10_X64'
        ) 'Inf2Cat'
        Write-Host 'Catalogs are unsigned; sign them before installation.'
    }
    Write-Host "Driver packages created at $InstallerRoot"
}
finally {
    Pop-Location
}
