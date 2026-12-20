# Run only the isolated setup gate, replacing all system operations with mocks.
$ErrorActionPreference = 'Stop'
$source = Get-Content "$PSScriptRoot/../installer/install.ps1" -Raw -Encoding UTF8
$null = [scriptblock]::Create($source)
$a = $source.IndexOf('function Register-DriverResume')
$b = $source.IndexOf('function Remove-ResumeFiles')
$c = $source.IndexOf('if ($TestPackage -and -not (Test-CurrentBootTestSigning))')
$d = $source.IndexOf('$SuiteComplete =', $c)
if ($a -lt 0 -or $b -le $a -or $c -lt 0 -or $d -le $c) { throw 'Missing setup logic' }
$body = $source.Substring($a,$b-$a) + $source.Substring($c,$d-$c)
$gate = [scriptblock]::Create($body.Replace('& bcdedit.exe','Invoke-MockBcd').Replace('exit 3010','throw "3010"'))
function Get-Item {
    $keyMock = [pscustomobject]@{}
    $keyMock | Add-Member ScriptMethod GetValue {
        param($valueName)
        if ($valueName -ne 'SerialPortHelperResume') { throw 'Unexpected registry value' }
        if ($case -eq 'pending') { return 'existing command' }
        return $null
    }
    return $keyMock
}
function New-Item {}
function Copy-Item { $script:copies++ }
function New-ItemProperty {
    if ($cmd.Length -gt 260 -or $cmd -notmatch '-ResumeInstall') { throw 'Invalid command' }
    $script:registered = $true
}
function Remove-ItemProperty { $script:registered = $false }
function Remove-ResumeFiles { $script:removed = $true }
function Invoke-MockBcd {
    $script:bcd++
    $script:LASTEXITCODE = [int]($case -eq 'blocked')
}
function Restart-Computer { $script:restart = $true }
function Test-CurrentBootTestSigning { $script:checks++; return $case -eq 'ready' }
function Read-Host {
    $script:prompts++
    if ($NonInteractive -or $ResumeInstall) { throw 'Unexpected prompt' }
    if ($case -eq 'cancel' -or ($prompts -eq 2 -and $case -ne 'now')) { return 'N' }
    return 'Y'
}
function Complete-Installer($ExitCode) { throw "$ExitCode" }
$RequiredFiles = 1..6
$CertificatePath = 'test.cer'
$ScriptDirectory = $PSScriptRoot
$ForceReinstall = $true
foreach ($case in 'production','ready','silent','cancel','later','now','pending','resume','blocked') {
    $TestPackage = $case -ne 'production'
    $NonInteractive = $case -eq 'silent'
    $ResumeInstall = $case -eq 'resume'
    $checks = $copies = $bcd = $prompts = 0
    $registered = $removed = $restart = $false
    try { & $gate 3>$null 6>$null; $result = 'continue' }
    catch { $result = $_.Exception.Message }
    $expected = @{production='continue';ready='continue';silent='3011';cancel='1223';later='3010';now='3010';pending='3010';resume='3011';blocked='*Secure Boot*'}
    $staged = $case -in 'later','now','blocked'
    if ($result -notlike $expected[$case] -or $checks -ne [int]$TestPackage -or
        $bcd -ne [int]$staged -or $copies -ne (10 * [int]$staged) -or
        $registered -ne ($case -in 'later','now') -or $removed -ne ($case -eq 'blocked') -or
        $restart -ne ($case -eq 'now')) { throw "$case failed: $result, $copies copies, $bcd BCD calls" }
    Write-Host "PASS $case"
}
