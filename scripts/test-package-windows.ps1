#Requires -Version 7.2
# Only run on locally built, trusted archives. The expected hash must come from the builder.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Archive,
    [Parameter(Mandatory)] [ValidatePattern('^[A-Fa-f0-9]{64}$')] [string] $Sha256,
    [switch] $Window
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$zip = (Resolve-Path -LiteralPath $Archive).Path
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $Sha256) { throw 'Archive digest mismatch' }
$name = [IO.Path]::GetFileNameWithoutExtension($zip)
$test = Join-Path $root "target/package/verify/$([Guid]::NewGuid().ToString('N'))"
$folder = Join-Path $test $name
$workspace = Join-Path $test '샘플 프로젝트'
$oldHome = $env:DUMBAGENT_HOME
$oldPath = $env:Path
$allowed = @('dumbagent.exe','dumbagent-desktop.exe','README.md','build.json','THIRD_PARTY_NOTICES.txt',
    'docs/dumbagent-development-plan.md','docs/implementation-status.md','docs/qwen35-9b-cpu.example.json',
    'docs/dumbagent-follow-up-development-plan.md','docs/follow-up-status.md','docs/m8-results.md',
    'docs/m9-results.md','docs/m10-results.md','docs/m12-web.md','docs/windows-package.md')
$runnerFiles = @('runner/DumbRunner.exe','runner/configs/text.json','runner/runner-notices.txt')
$files = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
$entries = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    foreach ($entry in $entries.Entries) {
        $rel = $entry.FullName.Replace('\','/')
        if (!$rel.StartsWith("$name/",[StringComparison]::Ordinal)) { throw 'Invalid ZIP root' }
        $path = $rel.Substring($name.Length + 1)
        if ($path -cin $runnerFiles -and $path -cnotin $allowed) { $allowed += $runnerFiles }
        # Earlier experimental archives predate the acceptance plan.
        if ($path -ceq 'docs/dumbagent-deferred-acceptance-plan.md' -and $path -cnotin $allowed) { $allowed += $path }
        if ($path -cmatch '^docs/[a-z0-9-]+-results\.md$' -and $path -cnotin $allowed) { $allowed += $path }
        if (($path -cne 'SHA256SUMS' -and $path -cnotin $allowed) -or !$files.Add($path)) {
            throw "Unexpected or duplicated archive member $path"
        }
    }
    if ($files.Count -ne $allowed.Count + 1) { throw 'Missing archive member' }
} finally { $entries.Dispose() }

[void][IO.Directory]::CreateDirectory($test)
[IO.Compression.ZipFile]::ExtractToDirectory($zip,$test)
$checked = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($line in Get-Content -LiteralPath "$folder/SHA256SUMS" -Encoding ascii) {
    if ($line -notmatch '^([A-F0-9]{64})  (.+)$') { throw 'Malformed SHA256SUMS' }
    $expected = $Matches[1]
    $relative = $Matches[2].Replace('\','/')
    if ($relative -cnotin $allowed -or !$checked.Add($relative)) { throw 'Unexpected digest target' }
    $actual = (Get-FileHash -LiteralPath (Join-Path $folder $relative) -Algorithm SHA256).Hash
    if ($actual -cne $expected) { throw "File digest mismatch for $relative" }
}
if ($checked.Count -ne $allowed.Count) { throw 'Incomplete SHA256SUMS' }
$manifest = Get-Content -LiteralPath "$folder/build.json" -Raw -Encoding utf8 | ConvertFrom-Json
if ($manifest.target -ne 'x86_64-pc-windows-msvc' -or $manifest.release_accepted -ne $false) {
    throw 'Unexpected architecture or acceptance status'
}

if ([bool]$manifest.runner_bundled -ne $files.Contains('runner/DumbRunner.exe')) {
    throw 'Runner manifest mismatch'
}
if ($manifest.runner_bundled -and $manifest.runner_commit -cnotmatch '^[0-9a-f]{40,64}$') {
    throw 'Missing runner revision'
}

function Invoke-PackageCli {
    $output = & "$folder/dumbagent.exe" @args
    if ($LASTEXITCODE) { throw "Packaged CLI failed on $($args[0]), exit $LASTEXITCODE" }
    $output
}

try {
    # Exercise the archive without the developer toolchain on PATH. This is
    # still the developer's Windows installation with its installed DLLs.
    $env:Path = "$env:SystemRoot\System32;$env:SystemRoot"
    foreach ($program in 'cargo.exe','rustc.exe','node.exe','cl.exe','msbuild.exe') {
        if (Get-Command $program -CommandType Application -ErrorAction SilentlyContinue) {
            throw "Unexpected development tool on test PATH: $program"
        }
    }
    $env:DUMBAGENT_HOME = Join-Path $test '앱 데이터'
    if (!$name.StartsWith("DumbAgent-$($manifest.version)-", [StringComparison]::Ordinal) -or
        (Invoke-PackageCli --version) -cne "dumbagent $($manifest.version)") {
        throw 'ZIP filename, manifest and CLI versions must match'
    }
    [void][IO.Directory]::CreateDirectory($workspace)
    'package_probe_v1' | Set-Content -LiteralPath "$workspace/테스트.txt" -Encoding utf8
    Invoke-PackageCli --help | Out-Null
    if ($manifest.runner_bundled) {
        & "$folder/runner/DumbRunner.exe" doctor
        if ($LASTEXITCODE) { throw 'Packaged DumbRunner failed to start' }
        $probe = & "$folder/dumbagent.exe" doctor --fast --workspace $workspace 2>&1
        if ($LASTEXITCODE -eq 0 -or ($probe | Out-String) -notmatch 'qwen25-coder-7b') {
            throw 'Expected the bundled server to report missing GGUF weights'
        }
    }
    $missingRunner = Join-Path $test '없는 러너.exe'
    $diagnosis = & "$folder/dumbagent.exe" doctor --fast --workspace $workspace --runner $missingRunner 2>&1
    if ($LASTEXITCODE -eq 0 -or ($diagnosis | Out-String) -notmatch 'DumbRunner|러너|실행 파일|runner') {
        throw 'Missing local runner was not diagnosed'
    }
    $events = @(Invoke-PackageCli exec --workspace $workspace --read-only --json '/tool search_text {"query":"package_probe_v1"}' | ConvertFrom-Json)
    if ($events[-1].status -ne 'success' -or !($events | Where-Object { $_.type -eq 'tool_finished' -and $_.result.output -match '테스트.txt' })) {
        throw 'Packaged Unicode workspace search failed'
    }
    $sessionId = $events[-1].session_id
    $history = @(Invoke-PackageCli history $sessionId --workspace $workspace | ConvertFrom-Json)
    if ($history.Count -ne $events.Count -or $history[-1].seq -ne $events[-1].seq) { throw 'CLI history mismatch' }
    Invoke-PackageCli summary $sessionId --workspace $workspace | Out-Null
    $worker = Invoke-PackageCli schedule status --workspace $workspace --json | ConvertFrom-Json
    if ($worker.running -ne $false) { throw 'Unexpected worker running in isolated app data' }
    $snapshot = Join-Path $test '백업'
    $restored = Join-Path $test '복원'
    $size = Invoke-PackageCli data inspect --home $env:DUMBAGENT_HOME | ConvertFrom-Json
    if ($size.databases -lt 2) { throw 'Missing session or schedule database' }
    if ($size.retention.sessions.bytes -le 0 -or $size.retention.schedules.bytes -le 0 -or
        $size.retention.web_cache.included_in_backup -ne $false -or !$size.retention.artifacts.policy) {
        throw 'Missing or inconsistent data retention report'
    }
    Invoke-PackageCli data backup --home $env:DUMBAGENT_HOME --to $snapshot | Out-Null
    Invoke-PackageCli data restore --from $snapshot --to $restored | Out-Null
    $env:DUMBAGENT_HOME = $restored
    $replay = @(Invoke-PackageCli history $sessionId --workspace $workspace | ConvertFrom-Json)
    if ($replay.Count -ne $history.Count -or $replay[-1].status -ne 'success') { throw 'Restored history failed' }
    Invoke-PackageCli fork $sessionId --workspace $workspace | Out-Null
    $preview = Invoke-PackageCli data diagnostics --home $restored | ConvertFrom-Json
    $diagnostic = Join-Path $test 'diagnostic.json'
    Invoke-PackageCli data diagnostics --home $restored --export $diagnostic --confirm-sha256 $preview.sha256 | Out-Null
    if ((Get-FileHash -LiteralPath $diagnostic -Algorithm SHA256).Hash -ne $preview.sha256 -or
        (Get-Content -LiteralPath $diagnostic -Raw -Encoding utf8) -match 'package_probe_v1|테스트\.txt|샘플 프로젝트|\\\\Users\\\\') {
        throw 'Diagnostic export failed integrity or privacy checks'
    }
    if ($Window) {
        foreach ($probeName in @('smoke-test','smoke-test-rich')) {
            $probeLog = Join-Path $test "gpui-$probeName.log"
            $probe = Start-Process -FilePath "$folder/dumbagent-desktop.exe" -ArgumentList "--$probeName" -WorkingDirectory $workspace -PassThru -WindowStyle Hidden -RedirectStandardError $probeLog
            # The in-app probe has a three-minute ceiling. Preserve its own report.
            if (!$probe.WaitForExit(210000)) { $probe.Kill(); throw "Packaged GPUI smoke timed out. See $probeLog" }
            $probe.WaitForExit()
            if ($probe.ExitCode) { throw "Packaged GPUI smoke failed, exit $($probe.ExitCode). See $probeLog" }
            Write-Host "GPUI smoke log $probeLog"
        }
    }
    Write-Host "Verified $($checked.Count) file hashes, CLI search, history, summary, schedule status, backup, restore, fork and diagnostics. GPUI tested $([bool]$Window)."
} finally {
    $env:DUMBAGENT_HOME = $oldHome
    $env:Path = $oldPath
}

