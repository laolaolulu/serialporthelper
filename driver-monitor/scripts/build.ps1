[CmdletBinding()]
param(
    [ValidateSet('debug', 'release')]
    [string]$Configuration = 'release',
    [switch]$SkipInfVerif,
    [switch]$SkipInf2Cat
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
$TargetTriple = 'x86_64-pc-windows-msvc'
$CargoArguments = @('build', '--target', $TargetTriple)
if ($Configuration -eq 'release') {
    $CargoArguments += '--release'
}

Push-Location $ProjectRoot
try {
    & cargo @CargoArguments
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }

    $BuildDirectory = Join-Path $ProjectRoot "target\$TargetTriple\$Configuration"
    $PackageDirectory = Join-Path (Split-Path -Parent $ProjectRoot) 'driver-installer'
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

    Write-Host "Package created at $PackageDirectory"
    if (-not $SkipInf2Cat) {
        Write-Host 'The generated catalog is unsigned; sign it before installation.'
    }
}
finally {
    Pop-Location
}
