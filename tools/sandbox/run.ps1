# Invoked by Windows Sandbox's LogonCommand, or by the Rust test guard (check only).
param([switch] $CheckIsolationOnly)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')

# Refuse BEFORE writing/copying anything or starting tests. Environment variables
# are not identity evidence. The host SID comes from the read-only per-run manifest.
$manifest = Get-Content -LiteralPath 'C:\in\manifest.json' -Raw | ConvertFrom-Json
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$service = Get-Service -Name CExecSvc -ErrorAction SilentlyContinue
Assert-SandboxIdentity $manifest $identity.Name $identity.User.Value ($null -ne $service -and $service.Status -eq 'Running')
if ($CheckIsolationOnly) { return }

$exitCode = 1
$passed = 0
$errorText = $null
try {
    New-Item -ItemType Directory -Path 'C:\work' -Force | Out-Null
    Copy-Item -LiteralPath 'C:\in\tests.exe' -Destination 'C:\work\tests.exe'
    Set-Location 'C:\work'
    # Everything the ACL tests modify lives on the guest's local filesystem.
    $env:TEMP = 'C:\work\temp'
    $env:TMP = $env:TEMP
    New-Item -ItemType Directory -Path $env:TEMP -Force | Out-Null
    $filter = 'permissions::in_sandbox::'
    $ErrorActionPreference = 'Continue'
    $listing = & 'C:\work\tests.exe' $filter --ignored --list --format terse 2>&1
    $listExit = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($listExit -ne 0) { throw "Test discovery failed (exit $listExit)." }
    Assert-SandboxTests ($listing -join "`n")

    $ErrorActionPreference = 'Continue'
    & 'C:\work\tests.exe' $filter --ignored --test-threads=1 --nocapture --color never > 'C:\out\results.txt' 2>&1
    $exitCode = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    $log = Get-Content -LiteralPath 'C:\out\results.txt' -Raw
    if ($exitCode -ne 0 -or -not (Test-SandboxSummary $log)) {
        throw "SA-033 tests failed or did not finish all eight checks (exit $exitCode)."
    }
    $passed = 8
}
catch {
    $errorText = $_.Exception.Message
    $exitCode = 1
    Add-Content -LiteralPath 'C:\out\results.txt' -Value "RUNNER ERROR: $errorText"
}

# Publish only after native stdout/stderr is closed. The host never accepts a
# partial file, a result from another run, zero tests or an exit code alone.
$result = [ordered]@{
    Protocol = 1
    RunId = $manifest.RunId
    Status = $(if ($exitCode -eq 0) { 'passed' } else { 'failed' })
    ExitCode = $exitCode
    Passed = $passed
    Error = $errorText
}
$result | ConvertTo-Json | Set-Content -LiteralPath 'C:\out\result.json.tmp' -Encoding UTF8
Move-Item -LiteralPath 'C:\out\result.json.tmp' -Destination 'C:\out\result.json'
if ($exitCode -ne 0) { throw $errorText }
