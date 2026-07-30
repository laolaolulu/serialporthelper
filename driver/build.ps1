[CmdletBinding()]
param(
    [ValidateSet('debug', 'release')]
    [string]$Configuration = 'release',
    [switch]$CheckOnly,
    [switch]$SkipInfVerif,
    [switch]$SkipInf2Cat
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'wdk-tools.ps1')

$Target = 'x86_64-pc-windows-msvc'
$RepositoryRoot = Split-Path -Parent $PSScriptRoot
$InstallerRoot = Join-Path $RepositoryRoot 'installer'

# bindgen 需要 libclang；优先使用调用方显式配置的目录。
if ([string]::IsNullOrWhiteSpace($env:LIBCLANG_PATH) -or
    -not (Test-Path (Join-Path $env:LIBCLANG_PATH 'libclang.dll'))) {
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

# 某些独立 WDK 只有 km 头文件，缺少配套 shared/ucrt；此时补入最新完整 SDK。
$KitsInclude = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Include'
$WdkHeaders = Get-ChildItem $KitsInclude -Directory |
    Where-Object { Test-Path (Join-Path $_.FullName 'km\crt') } |
    Sort-Object { [version]$_.Name } -Descending |
    Select-Object -First 1
if ($WdkHeaders -and
    -not (Test-Path (Join-Path $WdkHeaders.FullName 'shared\specstrings.h'))) {
    $SdkHeaders = Get-ChildItem $KitsInclude -Directory |
        Where-Object {
            (Test-Path (Join-Path $_.FullName 'shared\specstrings.h')) -and
            (Test-Path (Join-Path $_.FullName 'ucrt'))
        } |
        Sort-Object { [version]$_.Name } -Descending |
        Select-Object -First 1
    if (-not $SdkHeaders) {
        throw 'No complete Windows SDK headers were found for the installed WDK.'
    }
    $ExtraIncludes = "-I`"$($SdkHeaders.FullName)\shared`" -I`"$($SdkHeaders.FullName)\ucrt`""
    $env:BINDGEN_EXTRA_CLANG_ARGS =
        "$env:BINDGEN_EXTRA_CLANG_ARGS $ExtraIncludes".Trim()
}

# CheckOnly 只做 Rust/WDK 编译检查；普通模式继续生成可安装驱动包。
$CargoArguments = @(
    $(if ($CheckOnly) { 'check' } else { 'build' })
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
    $BuildRoot = Join-Path $PSScriptRoot "target\$Target\$Configuration"

    # Rust cdylib 产物实际是内核驱动，打包时改为 Windows 需要的 .sys 扩展名。
    $PackageFiles = @{
        (Join-Path $BuildRoot 'com_tool.dll')       = 'com_tool.sys'
        (Join-Path $BuildRoot 'com_virtual.dll')    = 'com_virtual.sys'
        (Join-Path $PSScriptRoot 'com_tool.inx')    = 'com_tool.inf'
        (Join-Path $PSScriptRoot 'com_virtual.inx') = 'com_virtual.inf'
    }
    foreach ($Source in $PackageFiles.Keys) {
        Copy-Item -Force $Source (Join-Path $InstallerRoot $PackageFiles[$Source])
    }

    $InfNames = @('com_tool.inf', 'com_virtual.inf')
    $StampInf = Find-WdkTool stampinf.exe
    $DriverDate = [DateTime]::UtcNow.ToString('MM/dd/yyyy')
    foreach ($InfName in $InfNames) {
        $InfPath = Join-Path $InstallerRoot $InfName
        $CatalogName = [IO.Path]::ChangeExtension($InfName, '.cat')
        Invoke-NativeTool $StampInf @(
            '-f', $InfPath, '-d', $DriverDate, '-v', '*',
            '-a', 'amd64', '-c', $CatalogName, '-k', '1.25'
        ) "stampinf for $InfName"
    }

    if (-not $SkipInfVerif) {
        $InfVerif = Find-WdkTool infverif.exe
        foreach ($InfName in $InfNames) {
            Invoke-NativeTool $InfVerif @(
                '/v', '/w', (Join-Path $InstallerRoot $InfName)
            ) "InfVerif for $InfName"
        }
    }

    if (-not $SkipInf2Cat) {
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
