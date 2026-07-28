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
$CargoArguments = @($(if ($CheckOnly) { 'check' } else { 'build' }), '--workspace',
    '--target', $TargetTriple)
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
        throw 'No complete Windows SDK header fallback was found.'
    }
    $FallbackArgs = "-I`"$($SdkHeaders.FullName)\shared`" -I`"$($SdkHeaders.FullName)\ucrt`""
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
    $PackageDirectory = Join-Path (Split-Path -Parent $ProjectRoot) 'driver-virtual-installer'
    New-Item -ItemType Directory -Force -Path $PackageDirectory | Out-Null
    Copy-Item -Force (Join-Path $BuildDirectory 'com_virtual.dll') `
        (Join-Path $PackageDirectory 'com_virtual.sys')
    Copy-Item -Force (Join-Path $BuildDirectory 'com_virtual_port.dll') `
        (Join-Path $PackageDirectory 'com_virtual_port.sys')
    Copy-Item -Force (Join-Path $ProjectRoot 'com_virtual_bus.inx') `
        (Join-Path $PackageDirectory 'com_virtual_bus.inf')
    Copy-Item -Force (Join-Path $ProjectRoot 'com_virtual_port.inx') `
        (Join-Path $PackageDirectory 'com_virtual_port.inf')
    Copy-Item -Force (Join-Path $ProjectRoot 'scripts\install.ps1') $PackageDirectory
    Copy-Item -Force (Join-Path $ProjectRoot 'scripts\uninstall.ps1') $PackageDirectory
    $PackageInclude = Join-Path $PackageDirectory 'include'
    $PackageDocs = Join-Path $PackageDirectory 'docs'
    New-Item -ItemType Directory -Force -Path $PackageInclude, $PackageDocs | Out-Null
    Copy-Item -Force (Join-Path $ProjectRoot 'include\com_virtual.h') $PackageInclude
    Copy-Item -Force (Join-Path $ProjectRoot 'docs\protocol.md') $PackageDocs
    Copy-Item -Force (Join-Path $ProjectRoot 'README.md') $PackageDirectory
    $SharedCertificate = Join-Path (Split-Path -Parent $ProjectRoot) `
        'driver-installer\com-monitor-test.cer'
    if (Test-Path $SharedCertificate) {
        Copy-Item -Force $SharedCertificate `
            (Join-Path $PackageDirectory 'com-virtual-test.cer')
    }

    $KitsBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $ToolRoot = Get-ChildItem -Path $KitsBin -Directory |
        Where-Object { Test-Path (Join-Path $_.FullName 'x64\stampinf.exe') } |
        Sort-Object { [version]$_.Name } -Descending |
        Select-Object -First 1
    if (-not $ToolRoot) {
        throw 'WDK stampinf.exe was not found.'
    }
    $StampInf = Join-Path $ToolRoot.FullName 'x64\stampinf.exe'
    $DriverDate = [DateTime]::UtcNow.ToString('MM/dd/yyyy')
    foreach ($InfName in @('com_virtual_bus.inf', 'com_virtual_port.inf')) {
        $InfPath = Join-Path $PackageDirectory $InfName
        $Catalog = [IO.Path]::ChangeExtension($InfName, '.cat')
        & $StampInf -f $InfPath -d $DriverDate -v '*' -a amd64 -c $Catalog -k 1.25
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
        foreach ($InfName in @('com_virtual_bus.inf', 'com_virtual_port.inf')) {
            & $InfVerif /v /w (Join-Path $PackageDirectory $InfName)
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
        & $Inf2Cat "/driver:$PackageDirectory" '/os:10_X64'
        if ($LASTEXITCODE -ne 0) {
            throw "Inf2Cat failed with exit code $LASTEXITCODE"
        }
    }
    Write-Host "Package created at $PackageDirectory"
}
finally {
    Pop-Location
}
