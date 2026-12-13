#Requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory,Position=0)][string]$Run,
    [switch]$Json
)
$ErrorActionPreference='Stop'

# Use only fields reported by the runner. An unavailable reading is null,
# never a zero-duration inference or a zero-byte memory peak.
function Get-ObservedMetric($Object, [string]$Name, [switch]$Integer) {
    if ($null -eq $Object) { return }
    $metric = $Object.PSObject.Properties[$Name]
    if ($null -eq $metric) { return }
    $value = $metric.Value
    if ($Integer) {
        if (($value -is [int] -or $value -is [long]) -and $value -ge 0 -and $value -le 9007199254740992L) {
            return $value
        }
    } elseif (($value -is [int] -or $value -is [long] -or $value -is [double]) -and
        [double]::IsFinite($value) -and $value -ge 0 -and $value -le 1e12) { return $value }
}

# A failed request can have no model_finished event. Keep the same nullable
# fields for every attempt and don't infer backend or timing from the model ID.
function Get-RequestMeasurements($Events, $Case) {
    $pending = $null
    $position=0
    $retry=$null
    foreach ($e in $Events) {
        if ($e.type -eq 'note') {
            if ($e.text -clike '모델 문맥 한도에 맞춰 다시 요청합니다.*') { $retry='context' }
            if ($e.text -clike '응답을 한 번 교정합니다.*') { $retry='correction' }
            continue
        }
        if ($e.type -eq 'model_started') {
            if ($e.model -cne $Case.model) { throw '요청 모델 불일치' }
            if ($null -ne $pending) {
                if ($retry) { $pending.status='retry' }
                $pending
            }
            $pending = [ordered]@{
                position=(++$position); startSeq=$e.seq; endSeq=$null; observed=$false
                status='missing-response'; retryReason=$retry; finishReason=$null
                elapsedMs=$null; clientQueueMs=$null; serverQueueMs=$null
                textLoadMs=$null; serverFirstTokenMs=$null; serverTotalMs=$null
                decodeMs=$null; decodeTokensPerSecond=$null; gpuLayers=$null
                peakGpuAllocatedBytes=$null; processPeakRamBytes=$null
                promptTokens=$null; completionTokens=$null
            }
            $retry=$null
            continue
        }
        if ($e.type -eq 'turn_ended' -and $null -ne $pending) {
            if ($e.status -in 'cancelled','failed') { $pending.status=$e.status }
        }
        if ($e.type -ne 'model_finished') { continue }
        if ($null -eq $pending) { throw '추론 시작 이벤트 없이 응답이 기록되었습니다.' }
        $pending.endSeq=$e.seq
        $pending.observed=$true
        $pending.status='response'
        if ($e.finish_reason -cin 'length','stop') { $pending.finishReason=$e.finish_reason }
        $pending.elapsedMs=Get-ObservedMetric $e 'elapsed_ms' -Integer
        $pending.clientQueueMs=Get-ObservedMetric $e 'queue_ms' -Integer
        $pending.serverQueueMs=Get-ObservedMetric $e.stats 'queue_ms'
        $pending.textLoadMs=Get-ObservedMetric $e.stats 'text_load_ms'
        $pending.serverFirstTokenMs=Get-ObservedMetric $e.stats 'ttft_ms'
        $pending.serverTotalMs=Get-ObservedMetric $e.stats 'total_ms'
        $pending.decodeMs=Get-ObservedMetric $e.stats 'decode_ms'
        $pending.decodeTokensPerSecond=Get-ObservedMetric $e.stats 'decode_tps'
        $pending.gpuLayers=Get-ObservedMetric $e.stats 'gpu_layers' -Integer
        $pending.peakGpuAllocatedBytes=Get-ObservedMetric $e.stats 'peak_gpu_allocated_bytes' -Integer
        $pending.processPeakRamBytes=Get-ObservedMetric $e.stats 'process_peak_ram_bytes' -Integer
        $pending.promptTokens=Get-ObservedMetric $e 'prompt_tokens' -Integer
        $pending.completionTokens=Get-ObservedMetric $e 'completion_tokens' -Integer
        $pending
        $pending=$null
    }
    if ($null -ne $pending) {
        if ($Case.timedOut) { $pending.status='timeout' }
        elseif ($Case.status -eq 'interrupted') { $pending.status='interrupted' }
        $pending
    }
}

function Get-TokenUsage($Requests, [bool]$MissingTrace) {
    $count=0
    $sum=[long]0
    foreach ($r in $Requests) {
        foreach ($metric in $r.promptTokens,$r.completionTokens) {
            if ($null -ne $metric) { $sum+=$metric; $count++ }
        }
    }
    [pscustomobject]@{
        reportedTokens=if ($count) { $sum }
        tokenCoverage=if (!$Requests.Count -and !$MissingTrace) { 'no-requests' }
            elseif (!$count) { 'unreported' }
            elseif ($MissingTrace -or $count -lt 2*$Requests.Count) { 'lower-bound' }
            else { 'complete' }
    }
}

# Engine approval_ms includes time spent waiting for an answer to a question.
# Use the aggregate to preserve sub-ms rounding only for approval-only turns.
function Get-ApprovalWait($Events,$InputWait) {
    $pending=$null
    $sum=[long]0
    $questions=$false
    $missing=$false
    foreach ($e in $Events) {
        if ($e.type -eq 'question_asked') { $questions=$true }
        if ($e.type -eq 'approval_requested') {
            if ($pending -or !$e.approval_id) { throw '승인 요청 순서 오류' }
            $pending=$e.approval_id
        }
        if ($e.type -eq 'approval_resolved') {
            if (!$pending -or $pending -cne $e.approval_id) { throw '승인 응답 식별자 불일치' }
            $pending=$null
            $ms=Get-ObservedMetric $e 'waited_ms' -Integer
            if ($null -eq $ms) { $missing=$true } else { $sum+=$ms }
        }
    }
    if ($pending -or !$Events.Count) { return }
    if (!$questions -and $null -ne $InputWait) { return $InputWait }
    if (!$missing) { return $sum }
}

# Each evaluation starts a fresh CLI session with a single prompt. Reject
# spliced logs before pairing starts with completions or subtracting waits.
function Assert-CaseEvents($Events,$Case) {
    if (!$Events.Count) {
        if ($Case.timedOut -or $Case.status -eq 'interrupted') { return }
        throw '문항 이벤트가 없습니다.'
    }
    $first=$Events[0]
    if ($first.type -cne 'turn_started' -or !$first.turn_id -or !$first.session_id -or
        $first.prompt -isnot [string] -or $Case.prompt -ne
            [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($first.prompt)))) {
        throw '문항 입력 또는 턴 식별자 불일치'
    }
    for ($i=0; $i -lt $Events.Count; $i++) {
        $e=$Events[$i]
        if ($e.turn_id -cne $first.turn_id -or $e.session_id -cne $first.session_id -or
            (Get-ObservedMetric $e 'seq' -Integer) -ne ($i+1) -or
            ($e.type -eq 'turn_started' -and $i) -or
            ($e.type -eq 'turn_ended' -and $i -ne ($Events.Count-1))) {
            throw '문항 이벤트의 순번 또는 세션 불일치'
        }
    }
}

$folder=(Resolve-Path -LiteralPath $Run).Path
if(Test-Path -LiteralPath (Join-Path $folder 'invalidated.json')){
    throw '무효로 표시된 회차는 집계할 수 없습니다.'
}
$meta=Get-Content -Raw -LiteralPath (Join-Path $folder 'metadata.json') | ConvertFrom-Json -Depth 40
$receiptPath=Join-Path $folder 'cli-snapshot.json'
$snapshotPath=Join-Path $folder 'verified-cli.exe'
$hasReceipt=Test-Path -LiteralPath $receiptPath
$hasName=[bool]$meta.PSObject.Properties['cliSnapshot']
if($hasName -or $hasReceipt -or (Test-Path -LiteralPath $snapshotPath)){
    # Never resolve an arbitrary executable path supplied by an archived event.
    if((!$hasName -and !$hasReceipt) -or
       ($hasName -and ($meta.cliSnapshot -isnot [string] -or $meta.cliSnapshot -cne 'verified-cli.exe')) -or
       $meta.cli -isnot [string] -or $meta.cli -notmatch '^[a-f0-9]{64}$'){
        throw 'CLI 사본 정보 오류'
    }
    if($hasReceipt){
        $file=Get-Item -LiteralPath $receiptPath -Force
        if($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or $file.Length -gt 16KB){
            throw 'CLI 사본 증빙 오류'
        }
        $receipt=Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json -Depth 8
        if($receipt.cli -isnot [string] -or $receipt.cli -ne $meta.cli -or
           $receipt.cliSnapshot -isnot [string] -or $receipt.cliSnapshot -cne 'verified-cli.exe'){
            throw 'CLI 사본 증빙 불일치'
        }
    }
    $snapshot=Get-Item -LiteralPath $snapshotPath -Force
    if($snapshot.PSIsContainer -or ($snapshot.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
       (Get-FileHash -LiteralPath $snapshot.FullName -Algorithm SHA256).Hash -ne $meta.cli){
        throw 'CLI 사본 해시 불일치'
    }
}
$cases=@(Get-ChildItem -LiteralPath $folder -File -Filter '*.json' | Where-Object Name -Match '^[AU]\d\d-(main|retry|early|skip)\.json$' | Sort-Object Name)
if(!$cases.Count){throw '완료된 문항 기록이 없습니다.'}
$rows=@(foreach($item in $cases){
    $v=Get-Content -Raw -LiteralPath $item.FullName | ConvertFrom-Json -Depth 40
    if($item.BaseName -cne $v.name -or $meta.model -cne $v.model){throw '회차·문항·모델 불일치'}
    $events=@(Get-Content -LiteralPath (Join-Path $folder ($item.BaseName+'.jsonl')) | Where-Object {$_} | ForEach-Object {$_ | ConvertFrom-Json -Depth 40})
    Assert-CaseEvents $events $v
    $requests=@(Get-RequestMeasurements $events $v)
    $usage=Get-TokenUsage $requests (!$events.Count)
    $calls=@($events|Where-Object type -EQ tool_finished)
    $end=@($events|Where-Object type -EQ turn_ended)
    $reproduced=@($v.outcome.checks|Where-Object reproduced)
    $same=@($reproduced|Where-Object {$_.passed -gt 0 -and $_.current})
    $complete=$v.name.EndsWith('-main') -and $v.ok -and $v.hidden -and $same.Count -gt 0 -and
        ($end.Count -eq 1) -and $end[0].status -eq 'success' -and $end[0].outcome.state -eq 'achieved' -and
        !$v.denied -and !$v.interventions -and !$v.timedOut
    $result=if(!$v.name.EndsWith('-main')){if($v.ok){'control-pass'}else{'control-fail'}}
        elseif($v.timedOut){'timeout'}elseif(!$end.Count){'interrupted'}elseif($v.denied){'denied'}
        elseif($v.interventions){'assisted'}elseif(!$reproduced.Count){'reproduction'}
        elseif(!$v.outcome.changed){'edit'}elseif(!$same.Count){'recheck'}elseif(!$v.hidden){'independent'}
        elseif(!$complete){'regression-or-report'}else{'complete'}
    $elapsed=Get-ObservedMetric $v 'elapsedMs' -Integer
    $inputWait=Get-ObservedMetric $v.outcome 'approval_ms' -Integer
    $approvalWait=Get-ApprovalWait $events $inputWait
    $adjusted=if($null -ne $approvalWait -and $null -ne $elapsed -and $elapsed -ge $approvalWait){
        $elapsed-$approvalWait
    }
    [pscustomobject]@{
        name=$v.name; result=$result; tools=$calls.Count; approvals=$v.approvals
        userApprovals=[int]$v.manualApprovals; interventions=$v.interventions; denied=$v.denied
        elapsedMs=$elapsed; inputWaitMs=$inputWait; approvalWaitMs=$approvalWait
        excludingApprovalMs=$adjusted; reportedTokens=$usage.reportedTokens; tokenCoverage=$usage.tokenCoverage
        modelRequests=$requests.Count; modelResponses=@($requests|Where-Object {$_.observed}).Count
        promptSha256=$v.prompt; missingTrace=(!$events.Count); requests=$requests
    }
})
$main=@($rows|Where-Object name -Match '-main$')
$completed=@($main|Where-Object result -EQ complete).Count
$scope=if($meta.runner){'local'}else{'mock'}
$mainRequests=@($main|ForEach-Object { $_.requests })
$mainUsage=Get-TokenUsage $mainRequests ([bool]@($main|Where-Object missingTrace).Count)
$report=[pscustomobject]@{
    group=$meta.group; mode=$scope; model=$meta.model; cli=$meta.cli; fixture=$meta.fixture
    attempted=$main.Count; completed=$completed; controls=($rows.Count-$main.Count)
    failedControls=@($rows|Where-Object result -EQ control-fail).Count
    mainUsage=[pscustomobject]@{
        modelRequests=$mainRequests.Count; modelResponses=@($mainRequests|Where-Object {$_.observed}).Count
        reportedTokens=$mainUsage.reportedTokens; tokenCoverage=$mainUsage.tokenCoverage
    }
    rows=$rows
}
if($Json){$report|ConvertTo-Json -Depth 8}else{
    Write-Output "$scope · $($meta.model) · $completed/$($main.Count) · controls $($report.controls)"
    $rows|Format-Table name,result,reportedTokens,tokenCoverage,tools,approvals,interventions,elapsedMs,excludingApprovalMs -AutoSize
}
