#Requires -Version 7.2
# Supply a trusted local v0.1 ZIP extraction and the independently known hash
# of its SHA256SUMS. The executables only see a new, isolated test home.
[CmdletBinding()]
param (
    [Parameter(Mandatory)] [string] $LegacyDirectory,
    [Parameter(Mandatory)] [ValidatePattern('^[a-fA-F0-9]{64}$')] [string] $ManifestSha256,
    [Parameter(Mandatory)] [string] $Cli,
    [Parameter(Mandatory)] [ValidatePattern('^[a-fA-F0-9]{64}$')] [string] $CliSha256
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$old = (Resolve-Path -LiteralPath $LegacyDirectory).Path
$new = (Resolve-Path -LiteralPath $Cli).Path
$manifest = Join-Path $old 'SHA256SUMS'
$allowed = @('docs\dumbagent-development-plan.md','docs\implementation-status.md',
    'docs\qwen35-9b-cpu.example.json','README.md','dumbagent.exe','dumbagent-desktop.exe')
$all = @(Get-ChildItem -LiteralPath $old -Recurse -Force)
if (($all | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) -or
    ($all | Where-Object { !$_.PSIsContainer }).Count -ne ($allowed.Count + 1)) {
    throw 'Legacy package has links or unexpected members'
}
if ((Get-FileHash -LiteralPath $manifest).Hash -ne $ManifestSha256) { throw 'Untrusted manifest' }
$hashes = @{}
foreach ($line in Get-Content -LiteralPath $manifest -Encoding ascii) {
    if ($line -notmatch '^([A-F0-9]{64})  (.+)$') { throw 'Malformed manifest' }
    $relative = $Matches[2]
    $expected = $Matches[1]
    if ($relative -cnotin $allowed -or $hashes.ContainsKey($relative)) { throw 'Unexpected manifest member' }
    if ((Get-FileHash -LiteralPath (Join-Path $old $relative)).Hash -ne $expected) { throw "Invalid $relative" }
    $hashes[$relative] = $expected
}
if ($hashes.Count -ne $allowed.Count) { throw 'Incomplete legacy package' }

$test = Join-Path $root "target/package/upgrade/$([guid]::NewGuid().ToString('N'))"
$project = Join-Path $test '새 프로젝트'
$before = Join-Path $test '이전 데이터'
$snapshot = Join-Path $test '백업'
$after = Join-Path $test '새 데이터'
$rollback = Join-Path $test '구버전 복원'
[void][IO.Directory]::CreateDirectory($project)
$legacy = Join-Path $test 'legacy.exe'
$current = Join-Path $test 'current.exe'
[IO.File]::Copy((Join-Path $old 'dumbagent.exe'),$legacy)
[IO.File]::Copy($new,$current)
if ((Get-FileHash -LiteralPath $legacy).Hash -ne $hashes['dumbagent.exe'] -or
    (Get-FileHash -LiteralPath $current).Hash -ne $CliSha256) { throw 'CLI hash mismatch' }

function Invoke-UpgradeProbe([string] $Program) {
    $output = & $Program @args
    if ($LASTEXITCODE) { throw "CLI failed on $($args[0]), exit $LASTEXITCODE" }
    $output
}
function Assert-UpgradeReplay([string] $Program) {
    $events = @(Invoke-UpgradeProbe $Program history $id --workspace $project | ConvertFrom-Json)
    if ($events.Count -ne $original.Count -or $events[-1].status -ne 'success') { throw 'History lost' }
    $jobs = @(Invoke-UpgradeProbe $Program schedule list --workspace $project --json | ConvertFrom-Json)
    $logs = @(Invoke-UpgradeProbe $Program schedule logs $job.id --workspace $project --json | ConvertFrom-Json)
    if ($jobs.Count -ne 1 -or $jobs[0].id -ne $job.id -or $logs.Count -ne 1) { throw 'Schedule lost or duplicated' }
    $fork = Invoke-UpgradeProbe $Program fork $id --workspace $project
    $branch = @(Invoke-UpgradeProbe $Program history $fork --workspace $project | ConvertFrom-Json)
    if ($fork -eq $id -or $branch.Count -ne $original.Count -or $branch[-1].session_id -ne $fork) {
        throw 'Fork lost history'
    }
}

$prior = $env:DUMBAGENT_HOME
$priorLocal = $env:LOCALAPPDATA
Push-Location -LiteralPath $project
try {
    $env:DUMBAGENT_HOME = $before
    $env:LOCALAPPDATA = Join-Path $test 'local'
    'upgrade_probe_01' | Set-Content -LiteralPath "$project/데이터.txt" -Encoding utf8
    Invoke-UpgradeProbe $legacy config --save --workspace $project | Out-Null
    $original = @(Invoke-UpgradeProbe $legacy exec --workspace $project --json --read-only '/tool search_text {"query":"upgrade_probe_01"}' | ConvertFrom-Json)
    $id = $original[-1].session_id
    if (!$id -or $original[-1].status -ne 'success') { throw 'Legacy task failed' }
    $job = Invoke-UpgradeProbe $legacy schedule add --workspace $project --json --at '2099-01-01T09:00:00+09:00' '/tool list_files {}' | ConvertFrom-Json
    if (!$job.id) { throw 'Legacy schedule unavailable' }
    $fingerprints = @{}
    foreach ($name in @('config.toml','sessions.sqlite3','schedule/jobs.json','schedule/runs.jsonl')) {
        $fingerprints[$name] = (Get-FileHash -LiteralPath (Join-Path $before $name)).Hash
    }
    Invoke-UpgradeProbe $current data backup --home $before --to $snapshot | Out-Null
    Invoke-UpgradeProbe $current data restore --from $snapshot --to $after | Out-Null
    $env:DUMBAGENT_HOME = $after
    Assert-UpgradeReplay $current
    $jobs = @(Invoke-UpgradeProbe $current schedule list --workspace $project --json | ConvertFrom-Json)
    if (!(Test-Path -LiteralPath "$after/schedule/ledger.sqlite3") -or $jobs.Count -ne 1) { throw 'Schedule migration failed' }
    Invoke-UpgradeProbe $current data restore --from $snapshot --to $rollback | Out-Null
    $env:DUMBAGENT_HOME = $rollback
    Assert-UpgradeReplay $legacy
    foreach ($name in $fingerprints.Keys) {
        if ((Get-FileHash -LiteralPath (Join-Path $before $name)).Hash -ne $fingerprints[$name]) {
            throw 'Original data changed'
        }
    }
    if ((Test-Path -LiteralPath "$before/schedule/ledger.sqlite3") -or
        (Test-Path -LiteralPath "$rollback/schedule/ledger.sqlite3")) { throw 'Legacy state migrated in place' }
    [ordered]@{
        verified_legacy_files = $hashes.Count
        legacy_sha256 = $hashes['dumbagent.exe']
        current_sha256 = $CliSha256
        history_events = $original.Count
        migrated_jobs = $jobs.Count
        rollback_and_fork = $true
        source_unchanged = $true
    } | ConvertTo-Json
} finally {
    $env:DUMBAGENT_HOME = $prior
    $env:LOCALAPPDATA = $priorLocal
    Pop-Location
}
