# Shared protocol and pure checks. Dot-sourcing this file has no side effects.
function Get-SandboxTests {
    @(
        'a_file_the_plugin_protects_for_itself'
        'a_folder_open_to_all_apps_is_reported'
        'a_folder_swapped_for_a_junction'
        'a_folder_without_permissions_is_left_alone'
        'a_protected_subfolder'
        'a_running_plugin_cannot_keep_writing'
        'downgrade_really_stops_writing'
        'grant_and_revoke_are_real'
    ) | ForEach-Object { 'permissions::in_sandbox::' + $_ }
}

function Assert-SandboxIdentity($Manifest, [string] $Name, [string] $Sid, [bool] $ContainerServiceRunning) {
    $parsed = [guid]::Empty
    if ($Manifest.Protocol -ne 1 -or -not [guid]::TryParse([string]$Manifest.RunId, [ref]$parsed) -or
        $Manifest.HostSid -notmatch '^S-1-5-21-\d+-\d+-\d+-\d+$') {
        throw 'Missing or invalid host manifest; refusing ACL tests.'
    }
    if ($Name -notmatch '^[^\\]+\\WDAGUtilityAccount$' -or $Sid -notmatch '^S-1-5-21-\d+-\d+-\d+-\d+$' -or
        $Sid -eq $Manifest.HostSid -or -not $ContainerServiceRunning) {
        throw 'Refused: requires the real Windows Sandbox token, a different SID from the host and running CExecSvc.'
    }
}

function Assert-SandboxTests([string] $Listing) {
    $actual = @($Listing -split '\r?\n' | Where-Object { $_ -match ': test$' } | ForEach-Object { $_ -replace ': test$', '' } | Sort-Object)
    $expected = @(Get-SandboxTests | Sort-Object)
    if ($actual.Count -ne $expected.Count -or (Compare-Object $expected $actual)) {
        throw 'Test discovery must select exactly the eight SA-033 tests; refusing empty, changed or unrelated suites.'
    }
}

function Test-SandboxSummary([string] $Log) {
    return $Log -match '(?m)^test result: ok\. 8 passed; 0 failed; 0 ignored; 0 measured; \d+ filtered out;'
}

function Assert-SandboxResult($Result, [string] $RunId, [string] $Log) {
    if ($Result.Protocol -ne 1 -or $Result.RunId -cne $RunId -or $Result.Status -cne 'passed' -or
        $Result.ExitCode -isnot [int] -or $Result.ExitCode -ne 0 -or $Result.Passed -isnot [int] -or
        $Result.Passed -ne 8 -or $Result.Error -or -not (Test-SandboxSummary $Log)) {
        throw 'Windows Sandbox did not report eight successful SA-033 tests for this run; inspect result.json and results.txt.'
    }
}

function Wait-SandboxResult([string] $ResultPath, [string] $RunId, [timespan] $Timeout, [scriptblock] $HasExited) {
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (-not (Test-Path -LiteralPath $ResultPath -PathType Leaf)) {
        if ($timer.Elapsed -ge $Timeout) { throw 'Windows Sandbox timed out without a complete result.' }
        if (& $HasExited) { throw 'Windows Sandbox exited without a complete result.' }
        Start-Sleep -Milliseconds 100
    }
    try { $result = Get-Content -LiteralPath $ResultPath -Raw | ConvertFrom-Json }
    catch { throw "Invalid sandbox result JSON: $($_.Exception.Message)" }
    $logPath = Join-Path (Split-Path $ResultPath) 'results.txt'
    $log = Get-Content -LiteralPath $logPath -Raw
    Assert-SandboxResult $result $RunId $log
}

function New-SandboxConfiguration([string] $InputPath, [string] $OutputPath) {
    $inputXml = [Security.SecurityElement]::Escape($InputPath)
    $outputXml = [Security.SecurityElement]::Escape($OutputPath)
    @"
<Configuration>
  <Networking>Disable</Networking>
  <ClipboardRedirection>Disable</ClipboardRedirection>
  <AudioInput>Disable</AudioInput>
  <VideoInput>Disable</VideoInput>
  <PrinterRedirection>Disable</PrinterRedirection>
  <MappedFolders>
    <MappedFolder><HostFolder>$inputXml</HostFolder><SandboxFolder>C:\in</SandboxFolder><ReadOnly>true</ReadOnly></MappedFolder>
    <MappedFolder><HostFolder>$outputXml</HostFolder><SandboxFolder>C:\out</SandboxFolder><ReadOnly>false</ReadOnly></MappedFolder>
  </MappedFolders>
  <LogonCommand><Command>powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\in\run.ps1</Command></LogonCommand>
</Configuration>
"@
}
