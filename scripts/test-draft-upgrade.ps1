#Requires -Version 7.2
# Test two trusted local CLI builds with a synthetic draft. Never contact a provider.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $LegacyCli,
    [Parameter(Mandatory)] [ValidatePattern('^[0-9a-fA-F]{64}$')] [string] $LegacySha256,
    [Parameter(Mandatory)] [string] $Cli,
    [Parameter(Mandatory)] [ValidatePattern('^[0-9a-fA-F]{64}$')] [string] $CliSha256
)
$ErrorActionPreference = 'Stop'
$base = Join-Path $PSScriptRoot "../target/package/draft-upgrade/$([guid]::NewGuid().ToString('N'))"
$test = [IO.Directory]::CreateDirectory($base).FullName
$project = [IO.Directory]::CreateDirectory((Join-Path $test '임시 프로젝트')).FullName
$original = Join-Path $test '이전 데이터'
$upgraded = Join-Path $test '이전 후'
$snapshot = Join-Path $test '원본 백업'
$restored = Join-Path $test '다시 복원'
$old = Join-Path $test 'previous.exe'
$new = Join-Path $test 'current.exe'
[IO.File]::Copy((Resolve-Path -LiteralPath $LegacyCli).Path, $old)
[IO.File]::Copy((Resolve-Path -LiteralPath $Cli).Path, $new)
if ((Get-FileHash -LiteralPath $old).Hash -ne $LegacySha256 -or
    (Get-FileHash -LiteralPath $new).Hash -ne $CliSha256) { throw 'Untrusted CLI digest' }
$marker = 'LOCAL_MOCK_BODY_' + [guid]::NewGuid().ToString('N')
$draftId = 'local-upgrade'

function Invoke-DraftTurn([string] $Program, [string] $Store, [string] $Tool, $Fields) {
    if ($Tool -cnotin 'save_draft','simulate_delivery' -or $Fields.id -cne $draftId) {
        throw 'Only the synthetic local fixture is permitted'
    }
    $psi = [Diagnostics.ProcessStartInfo]::new($Program)
    $psi.WorkingDirectory = $project
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $psi.RedirectStandardOutput = $psi.RedirectStandardError = $true
    $psi.StandardInputEncoding = $psi.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
    $psi.Environment['DUMBAGENT_HOME'] = $Store
    foreach ($arg in 'chat','--edit','--json') { $psi.ArgumentList.Add($arg) }
    $process = [Diagnostics.Process]::Start($psi)
    try {
        $errors = $process.StandardError.ReadToEndAsync()
        $process.StandardInput.WriteLine("/tool $Tool " + (ConvertTo-Json $Fields -Depth 8 -Compress))
        $approval = $callId = $output = $session = $null
        $accepted = $started = $ended = $false
        $clock = [Diagnostics.Stopwatch]::StartNew()
        while (!$ended) {
            $read = $process.StandardOutput.ReadLineAsync()
            $left = 90000 - $clock.ElapsedMilliseconds
            if ($left -le 0 -or !$read.Wait([int]$left) -or !$read.Result) { throw "No completed $Tool turn" }
            $event = $read.Result | ConvertFrom-Json -Depth 64
            if ($session -and $event.session_id -cne $session) { throw 'Unexpected session change' }
            if (!$event.session_id) { throw 'Missing synthetic session ID' }
            $session = $event.session_id
            switch -CaseSensitive ($event.type) {
                'approval_requested' {
                    if ($approval -or !$event.approval_id -or !$event.call_id -or $event.risk -cne 'write' -or
                        $event.call.name -cne $Tool -or $event.call.args.id -cne $draftId -or
                        $event.preview -notmatch '외부 전송 없음' -or !$event.preview.Contains($marker)) {
                        throw 'Unexpected local approval'
                    }
                    if ($Tool -ceq 'simulate_delivery' -and !$event.preview.Contains('모의 공급자')) {
                        throw 'Expected a local mock operation'
                    }
                    if ($Tool -ceq 'save_draft' -and $event.call.args.status -cne $Fields.status) {
                        throw 'Unexpected draft transition'
                    }
                    $approval = $event.approval_id
                    $callId = $event.call_id
                    $process.StandardInput.WriteLine('y')
                }
                'approval_resolved' {
                    if (!$approval -or $accepted -or $event.approval_id -cne $approval -or !$event.allow) {
                        throw 'Approval did not match'
                    }
                    $accepted = $true
                }
                'tool_started' {
                    if (!$accepted -or $started -or $event.call_id -cne $callId -or $event.call.name -cne $Tool) {
                        throw 'Unapproved or repeated tool start'
                    }
                    $started = $true
                }
                'tool_finished' {
                    if (!$started -or $output -or $event.call_id -cne $callId -or !$event.result.success) {
                        throw 'Local mock operation failed'
                    }
                    $output = $event.result.output
                }
                'turn_ended' {
                    if (!$output -or $event.status -cne 'success') { throw "Failed $Tool turn" }
                    $ended = $true
                    $lastSeq = $event.seq
                }
                'model_started' { throw 'A direct local operation must not start inference' }
            }
        }
        $process.StandardInput.WriteLine('/exit')
        if (!$process.WaitForExit(30000) -or $process.ExitCode -ne 0) { throw 'CLI shutdown failed' }
        $null = $errors.GetAwaiter().GetResult()
    } finally {
        if (!$process.HasExited) { $process.Kill($true); $process.WaitForExit() }
        $process.Dispose()
    }
    $env:DUMBAGENT_HOME = $Store
    $history = & $Program history $session --workspace $project
    if ($LASTEXITCODE -or !$history -or ($history -join '') -match "$marker|test@example\.org") {
        throw 'Missing or unsanitized durable history'
    }
    $last = $history | Select-Object -Last 1 | ConvertFrom-Json -Depth 64
    if ($last.type -cne 'turn_ended' -or $last.status -cne 'success' -or
        $last.seq -ne $lastSeq -or $last.session_id -cne $session) { throw 'Incomplete replay' }
    return $output
}

function Confirm-FixtureDraft([string] $Program, [string] $Store, $Draft) {
    foreach ($stage in 'editing','review','confirmed') {
        $fields = [ordered]@{id=$draftId; status=$stage}
        if ($stage -ceq 'editing') { $fields.draft = $Draft }
        $output = Invoke-DraftTurn $Program $Store 'save_draft' $fields
        if (!$output.Contains($stage)) { throw "Missing draft state $stage" }
    }
}

function Copy-FixtureStore([string] $Source, [string] $Backup, [string] $Destination) {
    $env:DUMBAGENT_HOME = $Source
    & $new data backup --home $Source --to $Backup | Out-Null
    if ($LASTEXITCODE) { throw 'Backup failed' }
    & $new data restore --from $Backup --to $Destination | Out-Null
    if ($LASTEXITCODE) { throw 'Restore failed' }
}

$oldHome = $env:DUMBAGENT_HOME
$oldPath = $env:Path
try {
    $env:Path = "$env:SystemRoot\System32;$env:SystemRoot"
    $send = @{id=$draftId}
    Confirm-FixtureDraft $old $original ([ordered]@{kind='email';to=@('test@example.org');subject='fixture';body=$marker})
    $first = Invoke-DraftTurn $old $original 'simulate_delivery' $send
    if (!$first.Contains('로컬 반영 1건')) { throw 'Legacy mock receipt missing' }
    $ledger = Join-Path $original 'drafts.sqlite3'
    $before = (Get-FileHash -LiteralPath $ledger).Hash
    Copy-FixtureStore $original $snapshot $upgraded
    $second = Invoke-DraftTurn $new $upgraded 'simulate_delivery' $send
    Confirm-FixtureDraft $new $upgraded ([ordered]@{body=$marker;subject='fixture';to=@('test@example.org');kind='email'})
    $third = Invoke-DraftTurn $new $upgraded 'simulate_delivery' $send
    Copy-FixtureStore $upgraded (Join-Path $test '후속 백업') $restored
    $fourth = Invoke-DraftTurn $new $restored 'simulate_delivery' $send
    foreach ($reply in $second,$third,$fourth) {
        if (!$reply.Contains('추가 반영 없음') -or $reply.Contains('로컬 반영 1건')) { throw 'Unexpected duplicate or unknown result' }
    }
    if ($second -cne $third -or $third -cne $fourth) { throw 'Reordering changed the request identity' }
    if ((Get-FileHash -LiteralPath $ledger).Hash -ne $before) { throw 'Legacy ledger changed' }
    [ordered]@{
        test_id=[IO.Path]::GetFileName($test)
        legacy_sha256=$LegacySha256; current_sha256=$CliSha256
        provider='local-mock'; first_applied=1; reconciled=3
        checked_histories=10; original_ledger_unchanged=$true
    } | ConvertTo-Json
} finally {
    $env:DUMBAGENT_HOME = $oldHome
    $env:Path = $oldPath
}
