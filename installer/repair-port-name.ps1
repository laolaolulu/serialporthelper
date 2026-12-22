# Reconcile only live com-virtual devices. Never reassign a port or change COM reservations.
[CmdletBinding(SupportsShouldProcess)]
param([ValidatePattern('^COM[1-9][0-9]*$')][string]$Port, [switch]$RepairAndTest)
$ErrorActionPreference = 'Stop'
if ($RepairAndTest) {
    $mapped = Get-Item 'HKLM:\HARDWARE\DEVICEMAP\SERIALCOMM'
    $active = @($mapped.GetValueNames() | ForEach-Object {
        if ($_ -match '^com-virtual-(COM[1-9][0-9]*)$' -and $mapped.GetValue($_) -eq $Matches[1]) {
            $Matches[1]
        }
    })
    if (!$Port -and $active.Count -eq 1) { $Port = $active[0] }
    if (!$Port) { $Port = Read-Host "Select virtual port ($($active -join ', '))" }
    if ($Port -notmatch '^COM[1-9][0-9]*$' -or $Port -notin $active) { throw 'Select a mapped virtual COM port.' }
    if (!$PSCmdlet.ShouldProcess($Port, 'Repair label and test open at 9600 8N1')) { return }
    $arguments = @('-NoProfile','-ExecutionPolicy','Bypass','-File',('"{0}"' -f $PSCommandPath),'-Port',$Port)
    $process = Start-Process -FilePath "$PSHOME\powershell.exe" -ArgumentList $arguments -Verb RunAs -PassThru -Wait
    if ($process.ExitCode -ne 0) { Write-Warning "Label repair failed ($($process.ExitCode)). Testing actual port anyway." }
    $serial = [System.IO.Ports.SerialPort]::new($Port,9600,[System.IO.Ports.Parity]::None,8,[System.IO.Ports.StopBits]::One)
    try {
        $serial.Open()
        Write-Host "PASS: $Port opened at 9600 8N1. Refresh the port list and select $Port." -ForegroundColor Green
    } catch {
        $reason = $_.Exception.GetBaseException()
        throw ("{0} open failed: {1} (HRESULT 0x{2:X8})" -f $Port,$reason.Message,$reason.HResult)
    } finally {
        $serial.Dispose()
    }
    return
}
if (-not ('SerialPortHelper.PortLabel' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
namespace SerialPortHelper {
    public static class PortLabel {
        [DllImport("cfgmgr32.dll", CharSet=CharSet.Unicode, ExactSpelling=true)]
        public static extern uint CM_Locate_DevNodeW(out uint dev, string id, uint flags);
        [DllImport("cfgmgr32.dll", CharSet=CharSet.Unicode, ExactSpelling=true)]
        public static extern uint CM_Set_DevNode_Registry_PropertyW(uint dev, uint prop, string text, uint size, uint flags);
    }
}
"@
}
$root = 'HKLM:\SYSTEM\CurrentControlSet\Enum\COMVIRTUAL\PORT'
$map = Get-Item 'HKLM:\HARDWARE\DEVICEMAP\SERIALCOMM'
$found = $false
foreach ($key in Get-ChildItem -LiteralPath $root) {
    if ($key.GetValue('Service') -ne 'com-virtual' -or
        $key.GetValue('HardwareID') -notcontains 'COMVIRTUAL\PORT') { continue }
    $number = (Get-Item -LiteralPath "$($key.PSPath)\Device Parameters").GetValue('PortName')
    if ($number -notmatch '^COM[1-9][0-9]*$' -or ($Port -and $Port -ne $number)) { continue }
    if ($key.PSChildName.Split('&')[-1] -ne $number -or
        $map.GetValue("com-virtual-$number") -ne $number) { continue }
    $found = $true
    $id = "COMVIRTUAL\PORT\$($key.PSChildName)"
    $old = $key.GetValue('FriendlyName')
    $label = "com-virtual ($number)"
    if ($old -eq $label) { Write-Output "$id already matches $label"; continue }
    if (!$PSCmdlet.ShouldProcess($id, "Change display name from '$old' to '$label'")) { continue }
    [uint32]$dev = 0
    $rc = [SerialPortHelper.PortLabel]::CM_Locate_DevNodeW([ref]$dev, $id, 0)
    if ($rc) { throw "Cannot locate $id (CONFIGRET $rc)" }
    # CM_DRP_FRIENDLYNAME, UTF-16 including the terminating NUL.
    $rc = [SerialPortHelper.PortLabel]::CM_Set_DevNode_Registry_PropertyW($dev, 13, $label, 2*($label.Length+1), 0)
    if ($rc) { throw "Cannot update $id (CONFIGRET $rc). Run in administrator PowerShell." }
    if ($key.GetValue('FriendlyName') -ne $label) { throw "Name verification failed for $id" }
    Write-Output "$old -> $label"
}
if (!$found) { throw 'No matching mapped com-virtual port. Keep the virtual port node running.' }
