# SA-033: builds on the host; runs ACL tests only in a fresh Windows Sandbox.
param([ValidateRange(30, 3600)] [int] $TimeoutSeconds = 900)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'common.ps1')

$sandbox = Join-Path ([Environment]::GetFolderPath('Windows')) 'System32\WindowsSandbox.exe'
if (-not (Test-Path -LiteralPath $sandbox -PathType Leaf)) {
    throw 'Windows Sandbox is unavailable. Enable it and restart before running this validation.'
}
if (Get-Process -Name WindowsSandbox, WindowsSandboxClient, WindowsSandboxServer -ErrorAction SilentlyContinue) {
    throw 'Close the existing Windows Sandbox first; this validation requires a fresh disposable session.'
}

$previousLocation = Get-Location
try {
    Set-Location (Split-Path (Split-Path $PSScriptRoot))
    # PowerShell 5.1 treats native stderr as errors under Stop. Check exit explicitly.
    $ErrorActionPreference = 'Continue'
    $out = & cargo +1.98.1-x86_64-pc-windows-msvc test --release --locked --bin dontStayAlone --no-run --message-format=json
    $buildExit = $LASTEXITCODE
    $ErrorActionPreference = 'Stop'
    if ($buildExit -ne 0) { throw "Test build failed (exit $buildExit)." }
    $executables = @($out | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.profile.test -and $_.target.name -eq 'dontStayAlone' -and $_.executable } |
        Select-Object -ExpandProperty executable)
    if ($executables.Count -ne 1 -or -not (Test-Path -LiteralPath $executables[0] -PathType Leaf)) {
        throw 'Cargo did not return exactly one application test executable.'
    }

    $runId = [guid]::NewGuid().ToString('D')
    $work = Join-Path ([IO.Path]::GetTempPath()) "stayalone-sandbox-$runId"
    $inputDir = New-Item -ItemType Directory -Path (Join-Path $work 'in')
    $resultDir = New-Item -ItemType Directory -Path (Join-Path $work 'out')
    Copy-Item -LiteralPath $executables[0] -Destination (Join-Path $inputDir.FullName 'tests.exe')
    foreach ($script in 'run.ps1', 'common.ps1') {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $script) -Destination $inputDir.FullName
    }
    $manifest = [ordered]@{
        Protocol = 1
        RunId = $runId
        HostSid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    }
    $manifest | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $inputDir.FullName 'manifest.json') -Encoding UTF8

    $wsb = Join-Path $work 'sa033.wsb'
    New-SandboxConfiguration $inputDir.FullName $resultDir.FullName |
        Set-Content -LiteralPath $wsb -Encoding UTF8
    Write-Host "SA-033 evidence: $($resultDir.FullName)"
    $process = Start-Process -FilePath $sandbox -ArgumentList ('"{0}"' -f $wsb) -WindowStyle Hidden -PassThru
    $resultPath = Join-Path $resultDir.FullName 'result.json'
    try {
        Wait-SandboxResult $resultPath $runId ([timespan]::FromSeconds($TimeoutSeconds)) { $process.HasExited }
    }
    catch {
        throw "$($_.Exception.Message) Evidence: $($resultDir.FullName). Close the sandbox before retrying."
    }
    Write-Host 'PASS: all eight SA-033 automated checks passed. Review OBSERVADO lines separately; this does not close SA-033.'
    Write-Host 'Close Windows Sandbox to discard the test account, profiles and ACLs.'
}
finally {
    Set-Location $previousLocation
}
