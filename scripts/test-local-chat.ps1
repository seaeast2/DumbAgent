#Requires -Version 7.2
# Windows CPU-only smoke test. It does not use a pre-existing server or the user's session database.
[CmdletBinding()]
param(
    [string]$Cli = (Join-Path $PSScriptRoot '../target/debug/dumbagent.exe'),
    [string]$RunnerRoot = 'D:\Works\Cpp\DumbRunner',
    [ValidateRange(30, 1800)][int]$TimeoutSeconds = 600,
    [switch]$CheckAttach
)

$ErrorActionPreference = 'Stop'
$utf8 = [Text.UTF8Encoding]::new($false)
$Cli = (Resolve-Path -LiteralPath $Cli).Path
$runner = (Resolve-Path -LiteralPath "$RunnerRoot/build/media-cpu/DumbRunner.exe").Path
$config = (Resolve-Path -LiteralPath "$RunnerRoot/configs/multimodal.json").Path
$model = ([IO.File]::ReadAllText($config) | ConvertFrom-Json).text
$tag = [guid]::NewGuid().ToString('N')
$name = "pine$($tag.Substring(0,4)).rs"
$prompts = @(
    "이번 대화에서 검토할 파일은 $name 입니다. 파일명만 그대로 답해 주세요.",
    "방금 지정한 작업 파일의 이름을 확장자까지 포함해 파일명만 답해 주세요.",
    "이 대화에서 제가 처음 지정한 파일 이름이 무엇이었나요? 파일명만 답해 주세요."
)
$base = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$temp = Join-Path $base "DumbAgent-Chat-$tag"
$project = Join-Path $temp 'empty'
$transcript = [Collections.Generic.List[string]]::new()
$results = [Collections.Generic.List[object]]::new()
$instances = [Collections.Generic.List[object]]::new()
$attachments = [Collections.Generic.List[object]]::new()

function New-ChatClient([string[]]$Parameters, [switch]$Guest) {
    $psi = [Diagnostics.ProcessStartInfo]::new($Cli)
    $psi.WorkingDirectory = $temp
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $psi.RedirectStandardOutput = $psi.RedirectStandardError = $true
    $psi.StandardInputEncoding = $psi.StandardOutputEncoding = $psi.StandardErrorEncoding = $utf8
    $psi.Environment['DUMBAGENT_HOME'] = Join-Path $temp 'home'
    $workspace = $project
    $launch = @('--runner', $runner, '--runner-config', $config)
    if ($Guest) {
        $psi.Environment['DUMBAGENT_HOME'] = Join-Path $temp 'guest-home'
        $workspace = [IO.Directory]::CreateDirectory((Join-Path $temp '연결 시험')).FullName
        $launch = @()
    }
    $psi.Environment['CUDA_VISIBLE_DEVICES'] = '-1'
    foreach ($argument in (@('--workspace', $workspace, '--json', '--chat-only', '--model', $model.id) + $launch + $Parameters)) {
        $psi.ArgumentList.Add($argument)
    }
    return [Diagnostics.Process]::Start($psi)
}

function Read-ChatLine([Diagnostics.Process]$Client, [int]$Seconds) {
    $next = $Client.StandardOutput.ReadLineAsync()
    if (!$next.Wait($Seconds * 1000)) { throw "Timed out waiting for CLI after $Seconds seconds" }
    if ($null -eq $next.Result) { throw 'CLI closed before the turn ended' }
    return $next.Result
}

function Get-RunnerChild([Diagnostics.Process]$Client) {
    # Match this exact parent and CPU executable. Other runners can be active at the same time.
    $children = @(Get-Process -Name DumbRunner -ErrorAction SilentlyContinue |
        Where-Object { $_.Parent.Id -eq $Client.Id -and ($_.Path -replace '^\\\\\?\\','') -eq $runner })
    if ($children.Count -ne 1) { throw "Expected one CPU runner owned by CLI $($Client.Id)" }
    $null = $children[0].Handle
    return $children[0]
}

function Get-ChatListener([Diagnostics.Process]$Server) {
    if ($Server.HasExited) { throw 'Owner runner exited' }
    $listeners = @(Get-NetTCPConnection -LocalAddress 127.0.0.1 -State Listen -OwningProcess $Server.Id -ErrorAction Stop)
    if ($listeners.Count -ne 1 -or $Server.HasExited) { throw 'No unique loopback port for this child' }
    $url = "http://127.0.0.1:$($listeners[0].LocalPort)"
    $health = Invoke-RestMethod -Uri "$url/health" -NoProxy -MaximumRedirection 0 -TimeoutSec 10
    if ($Server.HasExited -or $health.status -cne 'ok' -or $health.ready -isnot [bool] -or !$health.ready) {
        throw 'Runner not ready'
    }
    return $url
}

function Test-GuestChat([Diagnostics.Process]$Server, [string]$OwnerSession) {
    # Use only the live process handle obtained from the CLI we launched.
    $url = Get-ChatListener $Server
    $guest = New-ChatClient -Guest -Parameters @('chat','--endpoint',$url)
    $errors = $guest.StandardError.ReadToEndAsync()
    try {
        $prompt = '한글별이라고만 답하세요.'
        $guest.StandardInput.WriteLine($prompt)
        $session = $null
        $answer = $null
        $metrics = $null
        $seq = 0
        foreach ($kind in 'turn_started','model_started','model_finished','answer_ready','turn_ended') {
            $event = Read-ChatLine $guest $TimeoutSeconds | ConvertFrom-Json -Depth 32
            if (!$session) { $session = $event.session_id; $turn = $event.turn_id }
            $seq++
            if (!$session -or !$turn -or $session -eq $OwnerSession -or $event.session_id -cne $session -or
                $event.turn_id -cne $turn -or $event.seq -ne $seq -or $event.type -cne $kind) {
                throw 'Unexpected event from attached client'
            }
            switch ($kind) {
                'turn_started' {
                    if ($event.mode -cne 'chat' -or $event.prompt -cne $prompt) { throw 'Expected chat-only guest with unchanged prompt' }
                }
                'model_started' {
                    if ($event.model -cne $model.id) { throw 'Unexpected guest model' }
                    if (Get-Process -Name DumbRunner -ErrorAction SilentlyContinue | Where-Object { $_.Parent.Id -eq $guest.Id }) {
                        throw 'Guest launched a runner instead of attaching'
                    }
                }
                'model_finished' {
                    if ($event.finish_reason -cne 'stop' -or $event.completion_tokens -lt 1 -or $event.prompt_tokens -lt 1) { throw 'Missing guest inference' }
                    $metrics = $event
                }
                'answer_ready' { $answer = $event.text }
                'turn_ended' {
                    if ($event.status -cne 'success' -or [string]::IsNullOrWhiteSpace($answer)) { throw 'Guest turn failed' }
                }
            }
        }
        $guest.StandardInput.WriteLine('/exit')
        if (!$guest.WaitForExit(30000) -or $guest.ExitCode -ne 0) { throw 'Attached client did not exit cleanly' }
        if ((Get-ChatListener $Server) -cne $url) { throw 'Runner listener changed after guest exit' }
        $attachments.Add([pscustomobject]@{
            cli=$guest.Id; runner=$Server.Id; session=$session; events=$seq
            prompt=$prompt; answer=$answer
            promptTokens=$metrics.prompt_tokens; completionTokens=$metrics.completion_tokens
            exactAnswer=($answer.Trim() -ceq '한글별'); sameListenerReadyAfterExit=$true
        })
    } catch {
        if (!$guest.HasExited) { $guest.Kill($true); $guest.WaitForExit() }
        throw "$($_.Exception.Message) $($errors.Result)"
    } finally { $guest.Dispose() }
}

function Invoke-ChatBatch([int[]]$Indexes, [string]$Session) {
    $command = if ($Session) { @('resume', $Session) } else { 'chat' }
    $client = New-ChatClient -Parameters $command
    $diagnostics = $client.StandardError.ReadToEndAsync()
    $server = $null
    try {
        # resume emits the durable event stream before accepting new requests.
        foreach ($previous in $transcript) {
            if ((Read-ChatLine $client 120) -cne $previous) { throw 'Resumed history differs from live events' }
        }
        foreach ($index in $Indexes) {
            $watch = [Diagnostics.Stopwatch]::StartNew()
            $client.StandardInput.WriteLine($prompts[$index])
            $turn = $null
            $answer = $null
            $metrics = $null
            do {
                $line = Read-ChatLine $client $TimeoutSeconds
                $e = $line | ConvertFrom-Json -Depth 32
                if (!$Session) { $Session = $e.session_id }
                if ($e.session_id -cne $Session -or $e.seq -ne ($transcript.Count + 1)) { throw 'Inconsistent session/sequence' }
                $transcript.Add($line)
                if (!$turn) {
                    if ($e.type -ne 'turn_started' -or $e.mode -ne 'chat' -or $e.prompt -cne $prompts[$index]) {
                        throw 'Expected a text-only user turn'
                    }
                    $turn = $e.turn_id
                }
                if ($e.turn_id -cne $turn) { throw 'Unexpected turn ID' }
                switch ($e.type) {
                    'turn_started' {}
                    'model_started' {
                        if ($e.model -cne $model.id) { throw 'Unexpected model' }
                        if (!$server) { $server = Get-RunnerChild $client }
                    }
                    'model_finished' { $metrics = $e }
                    'answer_ready' { $answer = $e.text }
                    'turn_ended' {
                        if ($e.status -ne 'success') { throw $e.message }
                    }
                    default { throw "Unexpected event in chat-only mode: $($e.type)" }
                }
            } until ($e.type -eq 'turn_ended')
            $watch.Stop()
            if (!$metrics -or !$answer -or $metrics.finish_reason -ne 'stop' -or
                $metrics.prompt_tokens -lt 1 -or $metrics.completion_tokens -lt 1) { throw 'Missing answer or usage' }
            $server.Refresh()
            $client.Refresh()
            $row = [pscustomobject]@{
                number = $index + 1
                id = $turn
                prompt = $prompts[$index]
                filenameInPrompt = $prompts[$index].Contains($name)
                answer = $answer
                filenameInAnswer = $answer.Contains($name)
                exactAnswer = $answer.Trim() -ceq $name
                promptTokens = $metrics.prompt_tokens
                completionTokens = $metrics.completion_tokens
                inferenceMs = $metrics.elapsed_ms
                wallMs = $watch.ElapsedMilliseconds
                runnerPeakWorkingSetBytes = $server.PeakWorkingSet64
                cliPeakWorkingSetBytes = $client.PeakWorkingSet64
            }
            $results.Add($row)
            Write-Verbose ($row | ConvertTo-Json -Compress)
        }
        if ($CheckAttach -and !$instances.Count) { Test-GuestChat $server $Session }
        $client.StandardInput.WriteLine('/exit')
        if (!$client.WaitForExit(30000) -or $client.ExitCode -ne 0) { throw 'CLI did not shut down normally' }
        if (!$server.WaitForExit(10000)) { throw 'CPU runner remained alive after CLI shutdown' }
        $instances.Add([pscustomobject]@{cli=$client.Id; runner=$server.Id; reaped=$server.HasExited})
        return $Session
    } catch {
        if (!$client.HasExited) { $client.Kill($true); $client.WaitForExit() }
        throw "$($_.Exception.Message) $($diagnostics.Result)"
    } finally {
        if ($server) { $server.Dispose() }
        $client.Dispose()
    }
}

try {
    [void][IO.Directory]::CreateDirectory($project)
    $key = Invoke-ChatBatch -Indexes @(0,1) -Session ''
    $resumed = Invoke-ChatBatch -Indexes @(2) -Session $key
    if (!$key -or $resumed -cne $key -or $results.Count -ne 3) { throw 'Resume session mismatch' }
    if ($CheckAttach -and $attachments.Count -ne 1) { throw 'Missing attached guest check' }
    if ($results[1].filenameInPrompt -or $results[2].filenameInPrompt) { throw 'Filename leaked into a later user message' }
    $history = New-ChatClient -Parameters @('history',$key)
    $logErrors = $history.StandardError.ReadToEndAsync()
    try {
        foreach ($line in $transcript) {
            if ((Read-ChatLine $history 120) -cne $line) { throw 'Stored history differs from live events' }
        }
        if (!$history.WaitForExit(30000) -or $history.ExitCode -ne 0 -or $history.StandardOutput.ReadToEnd()) {
            throw "Unexpected history output. $($logErrors.Result)"
        }
    } finally {
        if (!$history.HasExited) { $history.Kill($true); $history.WaitForExit() }
        $history.Dispose()
    }
    [pscustomobject]@{
        session = $key
        filename = $name
        runMode = 'media-cpu, loopback, chat-only'
        runnerSha256 = (Get-FileHash -LiteralPath $runner).Hash
        model = $model.id
        configuredModelSha256 = $model.sha256
        sameSessionResumed = $true
        historyEventsVerified = $transcript.Count
        firstFilenameInHistory = ($transcript[0] | ConvertFrom-Json).prompt.Contains($name)
        turns = $results.ToArray()
        processes = $instances.ToArray()
        attachments = $attachments.ToArray()
    } | ConvertTo-Json -Depth 6
} finally {
    # Remove only this run's newly allocated scratch project and session store.
    if (Test-Path -LiteralPath $temp) {
        $owned = Get-Item -LiteralPath $temp -Force
        if ($owned.FullName -ceq [IO.Path]::GetFullPath($temp) -and
            $owned.Name -ceq "DumbAgent-Chat-$tag" -and
            $owned.Parent.FullName -eq [IO.Path]::TrimEndingDirectorySeparator($base) -and
            !($owned.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $owned.FullName -Recurse -Force
        }
    }
}
