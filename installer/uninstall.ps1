[CmdletBinding()]
param(
    [switch]$RestartPorts,
    [switch]$NonInteractive
)

$ErrorActionPreference = 'Stop'
$ToolService = 'com-tool'
$VirtualService = 'com-virtual'
$LegacyMonitorService = 'com-monitor'
$LegacyVirtualPortService = 'com-virtual-port'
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
    (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$ToolService") -or
    (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$LegacyMonitorService")
$HadMonitorState = $HadMonitorState -or [bool](Get-PortsUpperFilters |
    Where-Object {
        [string]::Equals($_, $ToolService,
            [StringComparison]::OrdinalIgnoreCase) -or
        [string]::Equals($_, $LegacyMonitorService,
            [StringComparison]::OrdinalIgnoreCase)
    })

$Devices = Get-PnpDevice -ErrorAction SilentlyContinue |
    Where-Object {
        $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
        $_.InstanceId -like 'ROOT\DEVGEN\COMVIRTUAL_BUS*' -or
        $_.InstanceId -like 'ROOT\COM-TOOL_VIRTUAL_SERIAL_BUS*' -or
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

$Existing = Get-PortsUpperFilters
$Remaining = @($Existing | Where-Object {
        -not [string]::Equals($_, $ToolService,
            [StringComparison]::OrdinalIgnoreCase) -and
        -not [string]::Equals($_, $LegacyMonitorService,
            [StringComparison]::OrdinalIgnoreCase)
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

if (Remove-DriverStorePackages -OriginalNames @(
        'com_virtual.inf', 'com_tool.inf',
        'com_monitor.inf', 'com_virtual_port.inf',
        'com_virtual_bus.inf')) {
    $RestartRequired = $true
}

foreach ($Service in @(
        $VirtualService, $ToolService,
        $LegacyVirtualPortService, $LegacyMonitorService)) {
    if (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service") {
        & sc.exe stop $Service | Out-Null
        & sc.exe delete $Service | Out-Null
        $DeleteExit = $LASTEXITCODE
        if ($DeleteExit -eq 1060) {
            Remove-Item -Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service" `
                -Recurse -Force -ErrorAction SilentlyContinue
            $DeleteExit = 0
        }
        if ($DeleteExit -ne 0 -or
            (Test-Path "HKLM:\SYSTEM\CurrentControlSet\Services\$Service")) {
            Write-Warning "$Service is still present or pending deletion."
            $RestartRequired = $true
        }
    }
}

Write-Host 'com-tool driver suite was removed.'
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
