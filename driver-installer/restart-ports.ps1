[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'

function Assert-Administrator {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run this script from an elevated PowerShell window.'
    }
}

Assert-Administrator

try {
    $Devices = @(Get-PnpDevice -Class Ports -PresentOnly -ErrorAction Stop |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_.InstanceId) })
} catch {
    if ($_.FullyQualifiedErrorId -like 'CmdletizationQuery_NotFound*') {
        $Devices = @()
    } else {
        throw
    }
}

if ($Devices.Count -eq 0) {
    Write-Host 'No present Ports-class devices were found.'
    return
}

$Failures = @()
foreach ($Device in $Devices) {
    Write-Host "Restarting $($Device.InstanceId) ($($Device.FriendlyName))..."
    & pnputil.exe /restart-device $Device.InstanceId
    if ($LASTEXITCODE -ne 0) {
        $Failures += $Device.InstanceId
    }
}

if ($Failures.Count -ne 0) {
    throw "Failed to restart Ports device(s): $($Failures -join ', ')"
}

Write-Host "Restarted $($Devices.Count) Ports-class device(s)."
