#Requires -Version 7.2
[CmdletBinding()]
param([string]$Cli = (Join-Path $PSScriptRoot '../target/debug/dumbagent.exe'))
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $Cli).Path
$base=Join-Path $PSScriptRoot ('../target/data-lifecycle/'+[guid]::NewGuid().ToString('N'))
$root=[IO.Directory]::CreateDirectory((Join-Path $base '프로젝트')).FullName
$state=[IO.Directory]::CreateDirectory((Join-Path $base 'state')).FullName
$old=$env:DUMBAGENT_HOME
try {
    $env:DUMBAGENT_HOME=$state
    $scriptPath=Join-Path $root 'sample.js'
    [IO.File]::WriteAllText($scriptPath,'const x=1;')
    $request='/tool apply_changes {"files":[{"path":"sample.js","edits":[{"old":"x=1","new":"x=2"}]},{"path":"memo.txt","content":"checked"}]}'
    $events=@($request,'y','/exit') | & $exe chat --edit --json --workspace $root | ForEach-Object {$_|ConvertFrom-Json -Depth 40}
    if($LASTEXITCODE){throw 'Batch fixture failed'}
    $approval=@($events|Where-Object type -EQ approval_requested)
    $results=@($events|Where-Object type -EQ tool_finished)
    if($approval.Count -ne 1 -or $approval[0].call.name -cne 'apply_changes' -or $results.Count -ne 1 -or !$results[0].result.success){throw 'Batch fixture was not applied'}
    $id=$results[0].result.checkpoint
    if($id -cnotmatch '^[a-f0-9]{64}$'){throw 'No checkpoint'}
    $files=@(Get-ChildItem (Join-Path $state 'checkpoints') -File -Recurse -Filter "$id.*")
    if($files.Count -ne 2){throw 'Expected a journal and a checkpoint'}
    $journal=($files | Where-Object Extension -EQ '.journal').FullName
    $preview=& $exe forget-checkpoint $id --workspace $root
    if($LASTEXITCODE -or !$preview.Contains('--confirm')){throw 'No retirement preview'}
    $review=[IO.File]::ReadAllText($journal)
    $incomplete=$review|ConvertFrom-Json
    $incomplete.phase='applying'
    [IO.File]::WriteAllText($journal,($incomplete|ConvertTo-Json -Depth 16 -Compress))
    & $exe forget-checkpoint $id --workspace $root --confirm 2>&1 | Out-Null
    if(!$LASTEXITCODE -or @($files|Where-Object {!(Test-Path -LiteralPath $_.FullName)}).Count){throw 'Incomplete batch must be retained'}
    [IO.File]::WriteAllText($journal,$review)
    & $exe forget-checkpoint $id --workspace $root --confirm | Out-Null
    if($LASTEXITCODE -or @($files|Where-Object {Test-Path -LiteralPath $_.FullName}).Count){throw 'Completed checkpoint still present'}
    if([IO.File]::ReadAllText($scriptPath) -cne 'const x=2;' -or [IO.File]::ReadAllText((Join-Path $root 'memo.txt')) -cne 'checked'){throw 'Project was touched by retirement'}
    Write-Output 'Checkpoint preview, interruption guard and retirement OK'
} finally {
    $env:DUMBAGENT_HOME=$old
}
