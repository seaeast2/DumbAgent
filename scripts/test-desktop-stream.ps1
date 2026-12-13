#Requires -Version 7.2
# Run from a trusted checkout with the Windows desktop and a streaming CPU runner.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Runner,
    [Parameter(Mandatory)] [string] $Config,
    [Parameter(Mandatory)] [ValidateNotNullOrEmpty()] [string] $Model,
    [ValidateRange(1,16)] [int] $Jobs = 2
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows desktop required' }
$runnerPath = (Get-Item -LiteralPath $Runner).FullName
$configPath = (Get-Item -LiteralPath $Config).FullName
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    # Ask Cargo for the artifact. The name changes with feature sets and toolchains.
    $tests = @(& cargo test --locked --offline --workspace -j $Jobs --bin dumbagent-desktop --no-run --message-format=json-render-diagnostics |
        ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'dumbagent-desktop' -and $_.profile.test -and $_.executable })
    if ($LASTEXITCODE -or $tests.Count -ne 1) { throw 'Expected one desktop test executable' }
    $exe = $tests[0].executable
    $digests = Get-FileHash -Algorithm SHA256 -LiteralPath $exe,$runnerPath,$configPath
    $base = Join-Path (Split-Path -Parent $exe) ('stream-window-' + [guid]::NewGuid().ToString('N'))
    $previous = @($env:DUMBAGENT_TEST_RUNNER, $env:DUMBAGENT_TEST_CONFIG, $env:DUMBAGENT_TEST_MODEL)
    try {
        $env:DUMBAGENT_TEST_RUNNER = $runnerPath
        $env:DUMBAGENT_TEST_CONFIG = $configPath
        $env:DUMBAGENT_TEST_MODEL = $Model
        $argsList = @('--exact','stream_window::stop_then_close_during_generation','--ignored','--nocapture','--test-threads=1')
        $test = Start-Process -FilePath $exe -ArgumentList $argsList -PassThru -WindowStyle Hidden `
            -RedirectStandardOutput "$base.out" -RedirectStandardError "$base.err"
    } finally {
        $env:DUMBAGENT_TEST_RUNNER, $env:DUMBAGENT_TEST_CONFIG, $env:DUMBAGENT_TEST_MODEL = $previous
    }
    $seen = @{}
    $name = [IO.Path]::GetFileNameWithoutExtension($runnerPath)
    while (!$test.WaitForExit(300)) {
        foreach ($proc in Get-Process -Name $name -ErrorAction SilentlyContinue) {
            if ($proc.Path -eq $runnerPath -and $proc.Parent.Id -eq $test.Id) {
                $seen[$proc.Id] = $proc.StartTime
            }
        }
        if ((Get-Date) -gt $test.StartTime.AddMinutes(5)) {
            if (!$test.HasExited) { $test.Kill($true) }
            throw "Desktop test timed out. See $base.err"
        }
    }
    $test.WaitForExit()
    Get-Content -LiteralPath "$base.out","$base.err" -Encoding utf8
    if ($test.ExitCode -ne 0 -or !(Select-String -LiteralPath "$base.out" -SimpleMatch '1 passed; 0 failed')) {
        throw "Desktop test did not pass. See $base.err"
    }
    if (!$seen.Count) { throw 'Could not verify the owned runner PID' }
    foreach ($childId in $seen.Keys) {
        $child = Get-Process -Id $childId -ErrorAction SilentlyContinue
        if ($child -and $child.StartTime -eq $seen[$childId]) { throw "Runner still alive: $childId" }
    }
    foreach ($file in $digests) {
        if ($file.Hash -ne (Get-FileHash -LiteralPath $file.Path).Hash) { throw 'File changed during the test' }
        "$($file.Hash)  $([IO.Path]::GetFileName($file.Path))"
    }
    "Desktop PID $($test.Id), owned runners exited $($seen.Keys -join ','), evidence $base"
} finally {
    Pop-Location
}
