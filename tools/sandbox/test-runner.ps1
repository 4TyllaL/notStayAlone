# Host-safe regressions: synthetic protocol/files only. No ACL/profile changes,
# no application launch and no Windows Sandbox launch. Requires no Pester module.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')
$count = 0
function Check([bool] $Condition, [string] $Message) {
    if (-not $Condition) { throw $Message }
    $script:count++
}
function Reject([scriptblock] $Action, [string] $Reason) {
    $errorText = $null
    try { & $Action } catch { $errorText = $_.Exception.Message }
    Check ($null -ne $errorText -and $errorText -like "*$Reason*") "Expected refusal containing '$Reason', got '$errorText'."
}

$runId = [guid]::NewGuid().ToString('D')
$hostSid = 'S-1-5-21-111-222-333-1001'
$guestSid = 'S-1-5-21-444-555-666-504'
$manifest = [pscustomobject]@{ Protocol = 1; RunId = $runId; HostSid = $hostSid }
Assert-SandboxIdentity $manifest 'GUEST\WDAGUtilityAccount' $guestSid $true
Check $true 'Guest identity should be accepted.'

# Spoofed USERNAME must not substitute for the real token or host SID check.
$previousUser = $env:USERNAME
try {
    $env:USERNAME = 'WDAGUtilityAccount'
    Reject { Assert-SandboxIdentity $manifest 'HOST\ordinary-user' $hostSid $true } 'Refused'
    Reject { Assert-SandboxIdentity $manifest 'HOST\WDAGUtilityAccount' $hostSid $true } 'Refused'
    Reject { Assert-SandboxIdentity $manifest 'GUEST\WDAGUtilityAccount' $guestSid $false } 'Refused'
    Reject { Assert-SandboxIdentity $null 'GUEST\WDAGUtilityAccount' $guestSid $true } 'manifest'
    Reject { Assert-SandboxIdentity ([pscustomobject]@{Protocol=1; RunId=$runId; HostSid=''}) 'GUEST\WDAGUtilityAccount' $guestSid $true } 'manifest'
}
finally { $env:USERNAME = $previousUser }

$listing = ((Get-SandboxTests | ForEach-Object { "${_}: test" }) -join "`n") + "`n8 tests, 0 benchmarks"
Assert-SandboxTests $listing
Check $true 'Expected SA-033 discovery should pass.'
Reject { Assert-SandboxTests '0 tests, 0 benchmarks' } 'exactly'
Reject { Assert-SandboxTests ($listing + "`nsandbox::tests::internet_permission_opens_the_network: test") } 'exactly'
Reject { Assert-SandboxTests ($listing -replace 'grant_and_revoke_are_real', 'unexpected_test') } 'exactly'

$summary = 'test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 266 filtered out; finished in 1.00s'
$good = [pscustomobject]@{ Protocol=1; RunId=$runId; Status='passed'; ExitCode=0; Passed=8; Error=$null }
Assert-SandboxResult $good $runId $summary
Check $true 'Matching successful report should pass.'
Reject { Assert-SandboxResult $good 'other-run' $summary } 'did not report'
Reject { Assert-SandboxResult $good $runId ($summary -replace '8 passed', '0 passed') } 'did not report'
Reject { Assert-SandboxResult $good $runId 'DONE' } 'did not report'
foreach ($pair in @(@('Status','failed'), @('ExitCode',1), @('ExitCode','0'), @('Passed',0), @('Protocol',2), @('Error','failed'))) {
    $bad = $good | ConvertTo-Json | ConvertFrom-Json
    $bad.($pair[0]) = $pair[1]
    Reject { Assert-SandboxResult $bad $runId $summary } 'did not report'
}
Reject { Assert-SandboxResult ([pscustomobject]@{Protocol=1; RunId=$runId; Status='passed'}) $runId $summary } 'did not report'

# Mapping is limited to dedicated input/output directories; XML metacharacters
# in a host path must not alter the configuration or expose another folder.
$inputPath = 'C:\scratch\input & <other>'
$outputPath = 'C:\scratch\output & <other>'
$xml = [xml](New-SandboxConfiguration $inputPath $outputPath)
$maps = @($xml.Configuration.MappedFolders.MappedFolder)
Check ($maps.Count -eq 2 -and $maps[0].HostFolder -ceq $inputPath -and $maps[0].ReadOnly -eq 'true' -and
    $maps[1].HostFolder -ceq $outputPath -and $maps[1].ReadOnly -eq 'false') 'Unsafe mapped folders or unescaped XML.'
Check ($xml.Configuration.Networking -eq 'Disable' -and $xml.Configuration.ClipboardRedirection -eq 'Disable' -and
    $xml.Configuration.AudioInput -eq 'Disable' -and $xml.Configuration.VideoInput -eq 'Disable' -and
    $xml.Configuration.PrinterRedirection -eq 'Disable') 'Host integrations must be disabled.'

$tempRoot = Join-Path ([IO.Path]::GetTempPath()) ('sa033-runner-regression-' + [guid]::NewGuid().ToString('D'))
New-Item -ItemType Directory -Path $tempRoot | Out-Null
try {
    $resultPath = Join-Path $tempRoot 'result.json'
    Reject { Wait-SandboxResult $resultPath $runId ([timespan]::FromMilliseconds(10)) { $false } } 'timed out'
    Reject { Wait-SandboxResult $resultPath $runId ([timespan]::FromSeconds(1)) { $true } } 'exited'
    Set-Content -LiteralPath $resultPath -Value '{' -Encoding UTF8
    Reject { Wait-SandboxResult $resultPath $runId ([timespan]::FromSeconds(1)) { $false } } 'Invalid'
    $good | ConvertTo-Json | Set-Content -LiteralPath $resultPath -Encoding UTF8
    Reject { Wait-SandboxResult $resultPath $runId ([timespan]::FromSeconds(1)) { $false } } 'results.txt'
    Set-Content -LiteralPath (Join-Path $tempRoot 'results.txt') -Value $summary -Encoding UTF8
    Wait-SandboxResult $resultPath $runId ([timespan]::FromSeconds(1)) { $true }
    Check $true 'Complete result should be accepted even after guest exit.'
}
finally {
    # Delete only the exact GUID directory created by this invocation.
    Remove-Item -LiteralPath $tempRoot -Recurse -Force
}

Write-Host "PASS: $count host-safe runner regressions. No ACLs or profiles touched."
