[CmdletBinding()]
param([switch]$KeepDriverPackages)

$ErrorActionPreference = 'Stop'
$Identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$Principal = [Security.Principal.WindowsPrincipal]::new($Identity)
if (-not $Principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Run uninstall.ps1 from an elevated PowerShell window.'
}

$Devices = Get-PnpDevice -ErrorAction SilentlyContinue |
    Where-Object {
        $_.InstanceId -like 'ROOT\COMVIRTUAL_BUS*' -or
        $_.InstanceId -like 'COMVIRTUAL\PORT*'
    } |
    Sort-Object { if ($_.InstanceId -like 'COMVIRTUAL\PORT*') { 0 } else { 1 } }
foreach ($Device in $Devices) {
    & pnputil.exe /remove-device $Device.InstanceId /subtree
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "Could not remove $($Device.InstanceId); a restart may be required."
    }
}

if (-not $KeepDriverPackages) {
    $Drivers = Get-WindowsDriver -Online |
        Where-Object {
            $_.ProviderName -eq 'laolaolulu' -and
            ($_.OriginalFileName -like '*com_virtual_bus.inf' -or
             $_.OriginalFileName -like '*com_virtual_port.inf')
        }
    foreach ($Driver in $Drivers) {
        & pnputil.exe /delete-driver $Driver.Driver /uninstall /force
        if ($LASTEXITCODE -ne 0) {
            Write-Warning "Could not remove Driver Store package $($Driver.Driver)."
        }
    }
}
Write-Host 'com-virtual devices were removed.'
