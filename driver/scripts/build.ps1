[CmdletBinding()]
param(
    [ValidateSet('debug', 'release')]
    [string]$Configuration = 'release',
    [switch]$CheckOnly,
    [switch]$SkipInfVerif,
    [switch]$SkipInf2Cat
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
$TargetTriple = 'x86_64-pc-windows-msvc'
$CargoArguments = @(
    $(if ($CheckOnly) { 'check' } else { 'build' })
    '--workspace'
    '--target'
    $TargetTriple
)
if (-not $CheckOnly -and $Configuration -eq 'release') {
    $CargoArguments += '--release'
}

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

# A standalone WDK can be newer than the installed Windows SDK. In that case
# its kernel CRT may include shared SDK headers that only exist in the older,
# complete SDK. Give bindgen those compatible shared/UCRT fallback paths.
$KitsInclude = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Include'
$KernelHeaders = Get-ChildItem -Path $KitsInclude -Directory |
    Where-Object { Test-Path (Join-Path $_.FullName 'km\crt') } |
    Sort-Object { [version]$_.Name } -Descending |
    Select-Object -First 1
if ($KernelHeaders -and
    -not (Test-Path (Join-Path $KernelHeaders.FullName 'shared\specstrings.h'))) {
    $SdkHeaders = Get-ChildItem -Path $KitsInclude -Directory |
        Where-Object {
            (Test-Path (Join-Path $_.FullName 'shared\specstrings.h')) -and
            (Test-Path (Join-Path $_.FullName 'ucrt'))
        } |
        Sort-Object { [version]$_.Name } -Descending |
        Select-Object -First 1
    if (-not $SdkHeaders) {
        throw "WDK $($KernelHeaders.Name) is missing shared SDK headers, and no complete Windows SDK fallback was found."
    }
    $FallbackArgs = @(
        "-I`"$($SdkHeaders.FullName)\shared`""
        "-I`"$($SdkHeaders.FullName)\ucrt`""
    ) -join ' '
    $env:BINDGEN_EXTRA_CLANG_ARGS = @(
        $env:BINDGEN_EXTRA_CLANG_ARGS
        $FallbackArgs
    ) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) } | ForEach-Object {
        $_.Trim()
    }
    $env:BINDGEN_EXTRA_CLANG_ARGS = $env:BINDGEN_EXTRA_CLANG_ARGS -join ' '
}

Push-Location $ProjectRoot
try {
    & cargo @CargoArguments
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($CargoArguments[0]) failed with exit code $LASTEXITCODE"
    }
    if ($CheckOnly) {
        return
    }

    $BuildDirectory = Join-Path $ProjectRoot "target\$TargetTriple\$Configuration"
    $InstallerRoot = Join-Path (Split-Path -Parent $ProjectRoot) 'installer'
    New-Item -ItemType Directory -Force -Path $InstallerRoot | Out-Null

    $ObsoletePackageFiles = @(
        'com_monitor.cat', 'com_monitor.inf', 'com_monitor.sys',
        'com_virtual_bus.cat', 'com_virtual_bus.inf',
        'com_virtual_port.cat', 'com_virtual_port.inf', 'com_virtual_port.sys'
    )
    foreach ($Name in $ObsoletePackageFiles) {
        Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $InstallerRoot $Name)
    }

    Copy-Item -Force (Join-Path $BuildDirectory 'com_tool.dll') `
        (Join-Path $InstallerRoot 'com_tool.sys')
    Copy-Item -Force (Join-Path $BuildDirectory 'com_virtual.dll') `
        (Join-Path $InstallerRoot 'com_virtual.sys')
    Copy-Item -Force (Join-Path $ProjectRoot 'inf\com_tool.inx') `
        (Join-Path $InstallerRoot 'com_tool.inf')
    Copy-Item -Force (Join-Path $ProjectRoot 'inf\com_virtual.inx') `
        (Join-Path $InstallerRoot 'com_virtual.inf')

    $PackageInclude = Join-Path $InstallerRoot 'include'
    $PackageDocs = Join-Path $InstallerRoot 'docs'
    New-Item -ItemType Directory -Force -Path $PackageInclude, $PackageDocs | Out-Null
    Copy-Item -Force (Join-Path $ProjectRoot 'include\com_virtual.h') $PackageInclude
    Copy-Item -Force (Join-Path $ProjectRoot 'docs\protocol.md') $PackageDocs

    $InfNames = @(
        'com_tool.inf'
        'com_virtual.inf'
    )

    $KitsBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $ToolRoot = Get-ChildItem -Path $KitsBin -Directory |
        Where-Object { Test-Path (Join-Path $_.FullName 'x64\stampinf.exe') } |
        Sort-Object { [version]$_.Name } -Descending |
        Select-Object -First 1
    if (-not $ToolRoot) {
        throw 'WDK stampinf.exe was not found.'
    }
    $StampInf = Join-Path $ToolRoot.FullName 'x64\stampinf.exe'
    # Inf2Cat compares DriverVer against UTC. Using StampInf's local date can
    # produce a postdated package between local midnight and UTC midnight.
    $DriverDate = [DateTime]::UtcNow.ToString('MM/dd/yyyy')
    foreach ($InfName in $InfNames) {
        $InfPath = Join-Path $InstallerRoot $InfName
        $Catalog = [IO.Path]::ChangeExtension($InfName, '.cat')
        & $StampInf -f $InfPath -d $DriverDate -v '*' -a amd64 `
            -c $Catalog -k 1.25
        if ($LASTEXITCODE -ne 0) {
            throw "stampinf failed for $InfName with exit code $LASTEXITCODE"
        }
    }

    if (-not $SkipInfVerif) {
        $InfVerif = Get-ChildItem (Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Tools') `
            -Recurse -Filter infverif.exe |
            Where-Object { $_.Directory.Name -eq 'x64' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1 -ExpandProperty FullName
        if (-not $InfVerif) {
            throw 'infverif.exe was not found.'
        }
        foreach ($InfName in $InfNames) {
            & $InfVerif /v /w (Join-Path $InstallerRoot $InfName)
            if ($LASTEXITCODE -ne 0) {
                throw "InfVerif failed for $InfName with exit code $LASTEXITCODE"
            }
        }
    }

    if (-not $SkipInf2Cat) {
        $Inf2Cat = Get-ChildItem $KitsBin -Recurse -Filter Inf2Cat.exe |
            Where-Object { $_.Directory.Name -in @('x64', 'x86') } |
            Sort-Object FullName -Descending |
            Select-Object -First 1 -ExpandProperty FullName
        if (-not $Inf2Cat) {
            throw 'Inf2Cat.exe was not found.'
        }
        & $Inf2Cat "/driver:$InstallerRoot" '/os:10_X64'
        if ($LASTEXITCODE -ne 0) {
            throw "Inf2Cat failed for $InstallerRoot with exit code $LASTEXITCODE"
        }
    }

    Write-Host "Driver packages created at $InstallerRoot"
    if (-not $SkipInf2Cat) {
        Write-Host 'The generated catalogs are unsigned; sign them before installation.'
    }
}
finally {
    Pop-Location
}
