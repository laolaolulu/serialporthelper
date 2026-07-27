[CmdletBinding()]
param(
    [switch]$RestartPorts,
    [switch]$DeleteService,
    [switch]$Quiet
)

$ErrorActionPreference = 'Stop'
$ServiceName = 'com-monitor'
$ClassKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'

function Assert-Administrator {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run this script from an elevated PowerShell window.'
    }
}

function Get-PortsUpperFilters {
    return @((Get-ItemProperty -Path $ClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue).UpperFilters) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}

function Request-WindowsRestart {
    Write-Warning 'Restart Windows to finish unloading com-monitor and refresh all Ports-class device stacks.'
    $RestartAnswer = Read-Host 'Restart Windows now? [y/N]'
    if ($RestartAnswer -match '^(?i:y|yes)$') {
        Write-Host 'Restarting Windows...'
        Restart-Computer -Force
        exit 0
    }

    Write-Host 'Restart was postponed. The uninstall will be completed after Windows restarts.'
    exit 3010
}

Assert-Administrator

$ServiceExists = Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName"
$Existing = Get-PortsUpperFilters
$FilterExists = $Existing | Where-Object {
    [string]::Equals($_, $ServiceName, [StringComparison]::OrdinalIgnoreCase)
}
if (-not $ServiceExists -and -not $FilterExists) {
    if (-not $Quiet) {
        Write-Host 'com-monitor is not installed.'
    }
    exit 0
}

# Detach on the next PnP start while preserving all other class filters.
$Remaining = $Existing | Where-Object {
    -not [string]::Equals($_, $ServiceName, [StringComparison]::OrdinalIgnoreCase)
}
if ($Remaining.Count -eq 0) {
    Remove-ItemProperty -Path $ClassKey -Name UpperFilters -ErrorAction SilentlyContinue
} else {
    Set-ItemProperty -Path $ClassKey -Name UpperFilters -Type MultiString -Value @($Remaining)
}

if ($RestartPorts) {
    Write-Warning 'Restarting all Ports-class devices. Existing serial connections will be interrupted.'
    & (Join-Path $PSScriptRoot 'restart-ports.ps1')
}

if ($DeleteService -and $ServiceExists) {
    & sc.exe stop $ServiceName | Out-Null
    & sc.exe delete $ServiceName | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw 'Could not delete the com-monitor service. Close all control handles and restart Windows before retrying.'
    }
    if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ServiceName") {
        Write-Warning 'The com-monitor service is pending deletion. Restart Windows to finish unloading the driver.'
    }
}

if (-not $Quiet) {
    Write-Host 'com-monitor was removed from the Ports-class UpperFilters list.'
    if (-not $RestartPorts) {
        Write-Host 'Restart Windows, or run with -RestartPorts, to detach existing device stacks.'
    }
    if (-not $DeleteService) {
        Write-Host 'Run with -DeleteService to remove the kernel service as well.'
    }
    Request-WindowsRestart
}
