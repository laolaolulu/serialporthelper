[CmdletBinding()]
param(
    [switch]$RestartPorts,
    [switch]$NonInteractive
)

$ErrorActionPreference = 'Stop'
$MonitorService = 'com-monitor'
$VirtualBusService = 'com-virtual'
$VirtualPortService = 'com-virtual-port'
$PortsClassKey =
    'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4D36E978-E325-11CE-BFC1-08002BE10318}'

function Assert-Administrator {
    $Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
    if (-not $Principal.IsInRole(
            [Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run this uninstaller from an elevated PowerShell window.'
    }
}

function Get-PortsUpperFilters {
    return @((Get-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue).UpperFilters) |
        Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
}

function Remove-DriverStorePackages {
    param([Parameter(Mandatory = $true)][string[]]$OriginalNames)

    $PendingRestart = $false
    $Drivers = Get-WindowsDriver -Online -ErrorAction SilentlyContinue |
        Where-Object {
            $Original = [IO.Path]::GetFileName($_.OriginalFileName)
            $OriginalNames -contains $Original
        }
    foreach ($Driver in $Drivers) {
        & pnputil.exe /delete-driver $Driver.Driver /uninstall /force
        if ($LASTEXITCODE -ne 0) {
            Write-Warning (
                "Could not remove Driver Store package $($Driver.Driver); " +
                'a restart may be required.')
            $PendingRestart = $true
        }
    }
    return $PendingRestart
}

Assert-Administrator
$RestartRequired = $false
$HadMonitorState =
    Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$MonitorService"
$HadMonitorState = $HadMonitorState -or [bool](Get-PortsUpperFilters |
    Where-Object {
        [string]::Equals(
            $_, $MonitorService, [StringComparison]::OrdinalIgnoreCase)
    })

$Devices = Get-PnpDevice -ErrorAction SilentlyContinue |
    Where-Object {
        $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
        $_.InstanceId -like 'COMVIRTUAL\PORT*'
    } |
    Sort-Object {
        if ($_.InstanceId -like 'COMVIRTUAL\PORT*') { 0 } else { 1 }
    }
foreach ($Device in $Devices) {
    & pnputil.exe /remove-device $Device.InstanceId /subtree
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "Could not remove $($Device.InstanceId)."
        $RestartRequired = $true
    }
}

if (Remove-DriverStorePackages -OriginalNames @(
        'com_virtual_port.inf', 'com_virtual_bus.inf')) {
    $RestartRequired = $true
}

$Existing = Get-PortsUpperFilters
$Remaining = @($Existing | Where-Object {
        -not [string]::Equals(
            $_, $MonitorService, [StringComparison]::OrdinalIgnoreCase)
    })
if ($Remaining.Count -eq 0) {
    Remove-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -ErrorAction SilentlyContinue
} else {
    Set-ItemProperty -Path $PortsClassKey -Name UpperFilters `
        -Type MultiString -Value $Remaining
}

if ($RestartPorts -and $HadMonitorState) {
    Write-Warning 'Restarting all Ports-class devices; serial connections will be interrupted.'
    & (Join-Path $PSScriptRoot 'restart-ports.ps1')
} elseif ($HadMonitorState) {
    $RestartRequired = $true
}

foreach ($Service in @(
        $VirtualPortService, $VirtualBusService, $MonitorService)) {
    if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service") {
        & sc.exe stop $Service | Out-Null
        & sc.exe delete $Service | Out-Null
        if ($LASTEXITCODE -ne 0 -or
            (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service")) {
            Write-Warning "$Service is still present or pending deletion."
            $RestartRequired = $true
        }
    }
}

if (Remove-DriverStorePackages -OriginalNames @('com_monitor.inf')) {
    $RestartRequired = $true
}

Write-Host 'SerialPort.Helper driver suite was removed.'
if ($RestartRequired) {
    if (-not $NonInteractive) {
        $Answer = Read-Host 'Restart Windows now? [y/N]'
        if ($Answer -match '^(?i:y|yes)$') {
            Restart-Computer -Force
        }
    }
    exit 3010
}
exit 0
