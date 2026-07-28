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
$PendingReboot = @()
foreach ($Device in $Devices) {
    Write-Host "Restarting $($Device.InstanceId) ($($Device.FriendlyName))..."
    $Output = & pnputil.exe /restart-device $Device.InstanceId 2>&1
    $Output | ForEach-Object { Write-Host $_ }
    $ExitCode = $LASTEXITCODE
    $OutputText = ($Output | Out-String)
    if ($OutputText -match 'System reboot is needed|pending system reboot') {
        $PendingReboot += $Device.InstanceId
    } elseif ($ExitCode -ne 0) {
        $Failures += $Device.InstanceId
    }
}

if ($Failures.Count -ne 0) {
    throw "Failed to restart Ports device(s): $($Failures -join ', ')"
}

if ($PendingReboot.Count -ne 0) {
    Write-Warning "Windows needs a restart to finish refreshing Ports device(s): $($PendingReboot -join ', ')"
} else {
    Write-Host "Restarted $($Devices.Count) Ports-class device(s)."
}
