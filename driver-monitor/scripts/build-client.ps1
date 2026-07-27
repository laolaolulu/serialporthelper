[CmdletBinding()]
param(
    [ValidateSet('Debug', 'Release')]
    [string]$Configuration = 'Release'
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
$OutputDirectory = Join-Path $ProjectRoot "target\win32-client\$Configuration"
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null

$Optimization = if ($Configuration -eq 'Release') { '/O2' } else { '/Od' }
$CompilerArguments = @(
    '/nologo',
    '/W4',
    '/WX',
    $Optimization,
    '/DUNICODE',
    '/D_UNICODE',
    '/I',
    (Join-Path $ProjectRoot 'include'),
    (Join-Path $ProjectRoot 'examples\win32-client\main.c'),
    "/Fo:$(Join-Path $OutputDirectory 'main.obj')",
    "/Fe:$(Join-Path $OutputDirectory 'com-monitor-client.exe')"
)

$Compiler = Get-Command cl.exe -ErrorAction SilentlyContinue
if ($Compiler) {
    & $Compiler.Source @CompilerArguments
} else {
    $VsWhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path $VsWhere)) {
        throw 'cl.exe and Visual Studio Installer\vswhere.exe were not found.'
    }
    $VisualStudioRoot = (& $VsWhere -latest -products '*' `
        -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
        -property installationPath | Select-Object -First 1)
    $DeveloperCommand = Join-Path $VisualStudioRoot 'Common7\Tools\VsDevCmd.bat'
    if (-not $VisualStudioRoot -or -not (Test-Path $DeveloperCommand)) {
        throw 'The Visual Studio x64 C++ build environment was not found.'
    }

    $QuotedArguments = $CompilerArguments | ForEach-Object {
        '"' + ($_ -replace '"', '""') + '"'
    }
    $CommandLine = 'call "{0}" -arch=x64 -host_arch=x64 >nul && cl.exe {1}' -f `
        $DeveloperCommand, ($QuotedArguments -join ' ')
    & cmd.exe /d /s /c $CommandLine
}
if ($LASTEXITCODE -ne 0) {
    throw "client build failed with exit code $LASTEXITCODE"
}

Write-Host "Client created at $OutputDirectory\com-monitor-client.exe"
