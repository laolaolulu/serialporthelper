# Isolate the functions under test. No actual devices or services are changed.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$abi = Get-Content "$root/driver/abi/src/virtual_port.rs" -Raw -Encoding UTF8
$ToolService = 'com-tool'
$RestartPorts = $true
function sc.exe { $script:LASTEXITCODE=$script:codes.Dequeue() }
function Start-Sleep {}
function Get-PnpDevice { if ($case -ne 'empty'){[pscustomobject]@{InstanceId='test';Status='OK';ConfigManagerErrorCode=0}} }
function Get-PnpDeviceProperty { [pscustomobject]@{Data=$(if ($case -eq 'other'){'\Driver\serial'}else{'\Driver\com-tool'})} }
function pnputil.exe { $script:calls++; $script:LASTEXITCODE=$script:pnpResult }
$files = @('installer/uninstall.ps1') + (@('sdk-net/DriverAssets/uninstall.ps1','sdk-rust/assets/uninstall.ps1') | Where-Object { Test-Path "$root/$_" })
foreach($file in $files){
 $s=Get-Content "$root/$file" -Raw -Encoding UTF8
 foreach($pair in @('QUERY_PORTS','QueryPorts'),@('REMOVE_PORT','RemovePort')){
   if($abi -notmatch ("IOCTL_{0}: u32 = ctl_code\(FILE_DEVICE_COM_VIRTUAL, (0x[0-9a-f]+)," -f $pair[0])){ throw 'Missing ABI definition' }
   $number=$Matches[1]
   if($s -notmatch ("Ioctl{0} =\s+[^;]*\({1}u << 2\)" -f $pair[1],$number)){ throw "IOCTL mismatch in $file" }
 }
 [void][scriptblock]::Create($s)
 $i=$s.IndexOf('function Remove-PnpDevices')
 $part=$s.Substring($i,$s.IndexOf('function Release-OwnedComDbClaims')-$i)
 . ([scriptblock]::Create($part.Replace('$timer.ElapsedMilliseconds -ge 15000','$script:codes.Count -eq 0')))
 foreach($list in @(,1060),@(0,1062,1072,1072,1060),@(0,0,0,1060),@(1072,1060),@(0,0,1060)){
   $script:codes=[Collections.Queue]::new([object[]]$list)
   if(Remove-ServiceEntry 'mock'){throw 'false pending'}
 }
 $script:codes=[Collections.Queue]::new([object[]]@(0,1052,1072,1072))
 if(-not (Remove-ServiceEntry 'mock')){throw 'missed pending'}
 $script:codes=[Collections.Queue]::new([object[]]@(0,0,5))
 try {Remove-ServiceEntry 'mock'; throw 'missed failure'}catch{if($_.Exception.Message -notmatch '5'){throw}}
 foreach($case in 'empty','other','ours','reboot'){
   $script:calls=0
   $script:pnpResult=if($case -eq 'reboot'){3010}else{0}
   if((Update-DetachedPorts) -ne ($case -eq 'reboot')){throw 'bad restart'}
   if($script:calls -ne [int]($case -in 'ours','reboot')){throw 'wrong device'}
 }
 $script:pnpResult=5
 try {Remove-PnpDevices @([pscustomobject]@{InstanceId='mock'}) 'port' 'port'; throw 'missed failure'}catch{if($_.Exception.Message -notmatch '5'){throw}}
 $install = Get-Content "$root/$(Split-Path $file)/install.ps1" -Raw -Encoding UTF8
 $i=$install.IndexOf('function Invoke-FullUninstall')
 $runner=$install.Substring($i,$install.IndexOf('trap {',$i)-$i)
 function Invoke-FakeUninstall { Write-Output 'Log output'; $script:LASTEXITCODE=$expected }
 $ScriptDirectory=$root
 if (-not $runner.Contains('& powershell.exe @Arguments')) { throw 'Unexpected uninstall invocation' }
 . ([scriptblock]::Create($runner.Replace('& powershell.exe @Arguments','Invoke-FakeUninstall')))
 foreach($expected in 0,1,3010) {
    $actual=@(Invoke-FullUninstall)
    if($actual.Count -ne 1 -or $actual[0] -ne $expected){throw 'Unexpected uninstall exit result'}
 }
 Write-Output "PASS $file"
}
