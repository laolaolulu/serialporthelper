[CmdletBinding()]
param(
    [ValidateSet('Debug', 'Release')]
    [string]$Configuration = 'Release'
)

$ErrorActionPreference = 'Stop'
$ProjectRoot = Split-Path -Parent $PSScriptRoot
$OutputDirectory = Join-Path $ProjectRoot "target\win32-client\$Configuration"
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null

$Compiler = Get-Command cl.exe -ErrorAction SilentlyContinue
if (-not $Compiler) {
    throw 'cl.exe was not found. Run this script from an x64 Native Tools Command Prompt.'
}

$Optimization = if ($Configuration -eq 'Release') { '/O2' } else { '/Od' }
& $Compiler.Source /nologo /W4 /WX $Optimization /DUNICODE /D_UNICODE `
    /I (Join-Path $ProjectRoot 'include') `
    (Join-Path $ProjectRoot 'examples\win32-client\main.c') `
    /Fe:(Join-Path $OutputDirectory 'com-monitor-client.exe')
if ($LASTEXITCODE -ne 0) {
    throw "client build failed with exit code $LASTEXITCODE"
}

Write-Host "Client created at $OutputDirectory\com-monitor-client.exe"
