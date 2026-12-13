#Requires -Version 7.2
# Synthetic records only. No CLI, model, project execution, or holdout registration.
$ErrorActionPreference='Stop'
$measure=Join-Path $PSScriptRoot 'Measure-AutonomousCoding.ps1'
$folder=[IO.Directory]::CreateDirectory(
    (Join-Path $PSScriptRoot "../../target/measurement-tests/$([guid]::NewGuid().ToString('N'))")
).FullName
@{model='mock';group='synthetic'} | ConvertTo-Json | Set-Content -LiteralPath "$folder/metadata.json"
$prompt='한글 측정 시험'
$hash=[Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($prompt)))
$start=@{type='turn_started';prompt=$prompt}
$ask=@{type='model_started';model='mock'}
$reply=@{type='model_finished';prompt_tokens=4;completion_tokens=2;elapsed_ms=220;queue_ms=17;finish_reason='length'
    stats=@{queue_ms=3.25;text_load_ms=0;ttft_ms=120.25;decode_ms=20;total_ms=150;gpu_layers=0;decode_tps=50}}
$done=@{type='turn_ended';status='failed';outcome=@{approval_ms=0}}
$approval=@{type='approval_requested';approval_id='request'}

function Write-CaseTrace([string]$Name, $Events, [switch]$Timeout) {
    $last=$Events[-1]
    $case=@{name=$Name;model='mock';prompt=$hash;elapsedMs=500;timedOut=$Timeout.IsPresent
        status=if ($last.type -eq 'turn_ended') {$last.status} else {'interrupted'}
        outcome=$last.outcome}
    $case|ConvertTo-Json -Depth 8|Set-Content -LiteralPath "$folder/$Name.json"
    $seq=0
    $lines=foreach($event in $Events){
        $record=@{seq=(++$seq);session_id='session';turn_id=$Name}
        foreach($key in $event.Keys){ $record[$key]=$event[$key] }
        $record | ConvertTo-Json -Compress -Depth 8
    }
    [IO.File]::WriteAllText("$folder/$Name.jsonl",($lines -join [Environment]::NewLine))
}

function Assert-Measurement([bool]$Passed,[string]$Label) {
    if (!$Passed) { throw "Invalid measurement $Label" }
}

Write-CaseTrace A01-main @($start,$ask,@{type='note';text='모델 문맥 한도에 맞춰 다시 요청합니다.'},$ask,$reply,
    @{type='note';text='응답을 한 번 교정합니다. PRIVATE_DETAIL'},$ask,@{type='turn_ended';status='cancelled'})
Write-CaseTrace A01-retry @($start,$ask,$reply,$done)
Write-CaseTrace A02-main @($start,$ask) -Timeout
Write-CaseTrace A03-main @($start,$ask,@{type='model_finished';completion_tokens=7;prompt_tokens='8'
    stats=@{ttft_ms=-1;gpu_layers=0.5;total_ms=1e13;decode_tps='1'}},$done)
Write-CaseTrace A04-main @($start,$ask,@{type='model_finished';prompt_tokens=0;completion_tokens=0},
    @{type='question_asked'},@{type='user_input'},$approval,
    @{type='approval_resolved';approval_id='request';waited_ms=21},
    @{type='turn_ended';status='failed';outcome=@{approval_ms=100}})
Write-CaseTrace A05-main @($start,$approval)
Write-CaseTrace A06-main @() -Timeout
$json=& $measure $folder -Json
$report=$json|ConvertFrom-Json
$rows=@{}
foreach($row in $report.rows){ $rows[$row.name]=$row }
$first=$rows['A01-main']
$requests=$first.requests
Assert-Measurement ($report.mainUsage.modelRequests -eq 6 -and $report.mainUsage.modelResponses -eq 3 -and
    $report.mainUsage.reportedTokens -eq 13 -and $report.mainUsage.tokenCoverage -eq 'lower-bound' -and
    $report.controls -eq 1) 'main excludes controls'
Assert-Measurement ($first.reportedTokens -eq 6 -and $first.tokenCoverage -eq 'lower-bound' -and
    $requests[0].status -eq 'retry' -and $requests[1].retryReason -eq 'context' -and
    $requests[2].retryReason -eq 'correction' -and $requests[2].status -eq 'cancelled' -and
    !$requests[2].observed -and $null -eq $requests[2].elapsedMs -and $json -notmatch 'PRIVATE_DETAIL') 'retries'
$r=$requests[1]
Assert-Measurement ($r.startSeq -eq 4 -and $r.endSeq -eq 5 -and $r.position -eq 2 -and
    $r.elapsedMs -eq 220 -and $r.serverTotalMs -eq 150 -and $r.serverFirstTokenMs -eq 120.25 -and
    $r.serverQueueMs -eq 3.25 -and $r.clientQueueMs -eq 17 -and $r.decodeMs -eq 20 -and
    $r.decodeTokensPerSecond -eq 50 -and $r.finishReason -eq 'length' -and $r.gpuLayers -eq 0 -and
    $r.textLoadMs -eq 0 -and $null -eq $r.processPeakRamBytes) 'runner fields'
$timeout=$rows['A02-main']
Assert-Measurement ($timeout.requests[0].status -eq 'timeout' -and $null -eq $timeout.reportedTokens -and
    $timeout.tokenCoverage -eq 'unreported') 'timeout without usage'
$partial=$rows['A03-main']
$r=$partial.requests[0]
Assert-Measurement ($partial.reportedTokens -eq 7 -and $partial.tokenCoverage -eq 'lower-bound' -and
    $null -eq $r.promptTokens -and $null -eq $r.gpuLayers -and $null -eq $r.serverFirstTokenMs -and
    $null -eq $r.serverTotalMs -and $null -eq $r.decodeTokensPerSecond) 'invalid or missing fields'
$zero=$rows['A04-main']
Assert-Measurement ($zero.tokenCoverage -eq 'complete' -and $zero.reportedTokens -eq 0 -and
    $zero.inputWaitMs -eq 100 -and $zero.approvalWaitMs -eq 21 -and $zero.excludingApprovalMs -eq 479) 'zero and wait split'
Assert-Measurement ($rows['A05-main'].tokenCoverage -eq 'no-requests' -and
    $null -eq $rows['A05-main'].excludingApprovalMs -and $rows['A06-main'].missingTrace -and
    $rows['A06-main'].tokenCoverage -eq 'unreported') 'unfinished approval and absent trace'

function Assert-RejectedTrace($Events,[string]$Reason) {
    Write-CaseTrace A01-main $Events
    try { & $measure $folder -Json | Out-Null }
    catch { if ($_.Exception.Message.Contains($Reason)) { return }; throw }
    throw "Unexpected acceptance $Reason"
}
Assert-RejectedTrace @($start,$reply,$done) '추론 시작'
Assert-RejectedTrace @($start,($ask+@{seq=3}),$done) '순번'
Assert-RejectedTrace @($start,($ask+@{turn_id='other'}),$done) '세션'
Assert-RejectedTrace @($start,@{type='model_started';model='other'},$done) '모델 불일치'
Assert-RejectedTrace @(@{type='turn_started';prompt='other'},$done) '문항 입력'
Assert-RejectedTrace @($start,$approval,@{type='approval_resolved';approval_id='other'},$done) '승인 응답'
$sample=Join-Path $folder 'verified-cli.exe'
[IO.File]::WriteAllText($sample, 'synthetic bytes')
$metadata=@{model='mock';group='synthetic';cli=(Get-FileHash -LiteralPath $sample).Hash;cliSnapshot='verified-cli.exe'}
$metadata | ConvertTo-Json | Set-Content -LiteralPath "$folder/metadata.json"
Write-CaseTrace A01-main @($start,$ask,$reply,$done)
& $measure $folder -Json | Out-Null
[IO.File]::WriteAllText($sample, 'changed bytes')
Assert-RejectedTrace @($start,$ask,$reply,$done) 'CLI 사본 해시'
$metadata.cliSnapshot='../other.exe'
$metadata | ConvertTo-Json | Set-Content -LiteralPath "$folder/metadata.json"
Assert-RejectedTrace @($start,$ask,$reply,$done) 'CLI 사본 정보'
$metadata.Remove('cliSnapshot')
$metadata.cli=(Get-FileHash -LiteralPath $sample).Hash
$metadata | ConvertTo-Json | Set-Content -LiteralPath "$folder/metadata.json"
Assert-RejectedTrace @($start,$ask,$reply,$done) 'CLI 사본 정보'
@{cli=$metadata.cli;cliSnapshot='verified-cli.exe'} | ConvertTo-Json | Set-Content -LiteralPath "$folder/cli-snapshot.json"
& $measure $folder -Json | Out-Null
@{cli=('0'*64);cliSnapshot='verified-cli.exe'} | ConvertTo-Json | Set-Content -LiteralPath "$folder/cli-snapshot.json"
Assert-RejectedTrace @($start,$ask,$reply,$done) 'CLI 사본 증빙 불일치'
'{}' | Set-Content -LiteralPath "$folder/invalidated.json"
Assert-RejectedTrace @($start,$ask,$reply,$done) '무효로 표시된'
'PASS · 7 measurement groups, 6 rejected traces and 5 rejected archive changes'
