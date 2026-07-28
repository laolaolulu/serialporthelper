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
$CargoArguments = @($(if ($CheckOnly) { 'check' } else { 'build' }), '--target', $TargetTriple)
if (-not $CheckOnly -and $Configuration -eq 'release') {
    $CargoArguments += '--release'
}

if ([string]::IsNullOrWhiteSpace($env:LIBCLANG_PATH) -or
    -not (Test-Path (Join-Path $env:LIBCLANG_PATH 'libclang.dll'))) {
    $LibClang = @(
        (Join-Path $env:ProgramFiles 'LLVM\bin\libclang.dll')
        (Join-Path ${env:ProgramFiles(x86)} 'LLVM\bin\libclang.dll')
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $LibClang) {
        throw 'libclang.dll was not found. Install LLVM or set LIBCLANG_PATH to its bin directory.'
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
    $PackageDirectory = Join-Path (Split-Path -Parent $ProjectRoot) `
        'driver-installer\drivers\monitor'
    New-Item -ItemType Directory -Force -Path $PackageDirectory | Out-Null
    Copy-Item -Force (Join-Path $BuildDirectory 'com_monitor.dll') `
        (Join-Path $PackageDirectory 'com_monitor.sys')
    Copy-Item -Force (Join-Path $ProjectRoot 'com_monitor.inx') `
        (Join-Path $PackageDirectory 'com_monitor.inf')

    $KitsBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $ToolRoot = Get-ChildItem -Path $KitsBin -Directory |
        Where-Object {
            Test-Path (Join-Path $_.FullName 'x64\stampinf.exe')
        } |
        Sort-Object { [version]$_.Name } -Descending |
        Select-Object -First 1
    if (-not $ToolRoot) {
        throw 'Windows Driver Kit tools (stampinf.exe) were not found.'
    }

    $StampInf = Join-Path $ToolRoot.FullName 'x64\stampinf.exe'
    $InfPath = Join-Path $PackageDirectory 'com_monitor.inf'
    # Inf2Cat compares DriverVer against UTC. Using StampInf's local date can
    # produce a postdated package between local midnight and UTC midnight.
    $DriverDate = [DateTime]::UtcNow.ToString('MM/dd/yyyy')
    & $StampInf -f $InfPath -d $DriverDate -v '*' -a amd64 -c com_monitor.cat -k 1.25
    if ($LASTEXITCODE -ne 0) {
        throw "stampinf failed with exit code $LASTEXITCODE"
    }

    if (-not $SkipInfVerif) {
        $KitsTools = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Tools'
        $InfVerif = Get-ChildItem -Path $KitsTools -Recurse -Filter 'infverif.exe' |
            Where-Object { $_.Directory.Name -eq 'x64' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1 -ExpandProperty FullName
        if (-not $InfVerif) {
            throw 'infverif.exe was not found.'
        }
        & $InfVerif /v /w $InfPath
        if ($LASTEXITCODE -ne 0) {
            throw "InfVerif failed with exit code $LASTEXITCODE"
        }
    }

    if (-not $SkipInf2Cat) {
        $Inf2Cat = Get-ChildItem -Path $KitsBin -Recurse -Filter 'Inf2Cat.exe' |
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

    Write-Host "Monitor package created at $PackageDirectory"
    if (-not $SkipInf2Cat) {
        Write-Host 'The generated catalog is unsigned; sign it before installation.'
    }
}
finally {
    Pop-Location
}
