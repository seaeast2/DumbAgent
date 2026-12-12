#Requires -Version 7.2
[CmdletBinding()]
param(
    [string] $Cli = (Join-Path $PSScriptRoot '../../target/debug/dumbagent.exe'),
    [string] $Endpoint = 'http://127.0.0.1:1234',
    [string] $Runner,
    [string] $RunnerConfig,
    [string] $Model,
    [ValidateSet('All', 'Read', 'Edit')] [string] $Kind = 'All',
    [string] $CaseName,
    [ValidateRange(1, 3600)] [int] $TimeoutSeconds = 300,
    [System.Collections.IDictionary] $Metadata,
    [switch] $SelfTest
)

$ErrorActionPreference = 'Stop'
$utf8 = [Text.UTF8Encoding]::new($false)
$fixture = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../tests/fixtures/settings-demo')).Path
$cases = Get-Content -LiteralPath "$PSScriptRoot/cases.json" -Raw -Encoding utf8 | ConvertFrom-Json
$source = [IO.File]::ReadAllText("$fixture/src/lib.rs").ReplaceLineEndings([char]10)
$fixed = $source.Replace($cases[0].broken, $cases[0].fixed)
$output = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot "../../target/evaluation/$([guid]::NewGuid().ToString('N'))"))
[void][IO.Directory]::CreateDirectory($output)
$cargo = if ($SelfTest -or $Kind -ne 'Read') { (Get-Command cargo -CommandType Application | Select-Object -First 1).Source }

function Initialize-Project([string] $Root, [string] $Text) {
    [void][IO.Directory]::CreateDirectory("$Root/src")
    [void][IO.Directory]::CreateDirectory("$Root/tests")
    [IO.File]::Copy("$fixture/Cargo.toml", "$Root/Cargo.toml")
    [IO.File]::Copy("$fixture/tests/settings.rs", "$Root/tests/settings.rs")
    [IO.File]::WriteAllText("$Root/src/lib.rs", $Text, $utf8)
}

function Test-ExactProject([string] $Root, [string] $Expected) {
    $items = @(Get-ChildItem -LiteralPath $Root -Recurse -Force)
    if ($items.Count -ne 5) { return $false }
    foreach ($item in $items) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { return $false }
        $path = [IO.Path]::GetRelativePath($Root, $item.FullName).Replace('\', '/')
        if ($path -cnotin @('src', 'tests', 'Cargo.toml', 'src/lib.rs', 'tests/settings.rs')) { return $false }
    }
    foreach ($path in @('Cargo.toml', 'tests/settings.rs')) {
        if ((Get-FileHash -LiteralPath "$Root/$path").Hash -cne (Get-FileHash -LiteralPath "$fixture/$path").Hash) {
            return $false
        }
    }
    return [IO.File]::ReadAllText("$Root/src/lib.rs").Equals($Expected, [StringComparison]::Ordinal)
}

function Test-ApprovedPatch($Request, [string] $Broken, [string] $Root) {
    if ($Request.risk -cne 'write' -or $Request.call.name -cne 'apply_patch') { return $false }
    $patch = $Request.call.args
    if ($patch.path -cne 'src/lib.rs' -or $patch.old -isnot [string] -or $patch.new -isnot [string] -or
        $patch.old.Length -eq 0 -or $patch.PSObject.Properties.Name.Count -ne 3) { return $false }
    $offset = $Broken.IndexOf($patch.old, [StringComparison]::Ordinal)
    if ($offset -lt 0 -or $offset -ne $Broken.LastIndexOf($patch.old, [StringComparison]::Ordinal)) { return $false }
    if (!$Broken.Replace($patch.old, $patch.new).Equals($fixed, [StringComparison]::Ordinal)) { return $false }
    $diff = ([string]$Request.preview).ReplaceLineEndings([char]10).Split([char]10)
    $before = $Broken.Split([char]10)
    $after = $fixed.Split([char]10)
    if ($diff[0] -cne 'src/lib.rs' -or $diff[1] -cne '--- src/lib.rs' -or $diff[2] -cne '+++ src/lib.rs') {
        return $false
    }
    for ($i = 0; $i -lt $before.Length; $i++) {
        if ($before[$i] -cne $after[$i]) {
            if ($diff -cnotcontains ('-' + $before[$i]) -or $diff -cnotcontains ('+' + $after[$i])) { return $false }
        }
    }
    return Test-ExactProject $Root $Broken
}

function Invoke-Regression([string] $CaseDir, [string] $Text) {
    # Compile a fresh copy of known text only. No model-defined code, commands or paths.
    $project = "$CaseDir/regression"
    Initialize-Project $project $Text
    Push-Location -LiteralPath $project
    try {
        $PSNativeCommandUseErrorActionPreference = $false
        & $cargo test --offline --quiet --target-dir "$output/build" *> "$CaseDir/cargo.log"
        return $LASTEXITCODE
    } finally { Pop-Location }
}

function Invoke-Case($Case, [string] $Mode, [string] $Broken) {
    $dir = "$output/$Mode-$($Case.symbol)"
    $root = "$dir/project"
    Initialize-Project $root $Broken
    $isEdit = $Mode -eq 'Edit'
    $line = ($Broken.Split([char]10) | Select-String -SimpleMatch "pub fn $($Case.symbol)(").LineNumber
    $location = "src/lib.rs:$line"
    $prompt = if ($isEdit) {
        "$($Case.edit) src/lib.rs에 apply_patch를 한 번만 사용하고 완료해 줘. 명령 실행은 내가 할게."
    } else {
        "$($Case.read) 파일에서 검색하고 경로:줄번호 형식으로 답해 줘."
    }
    $psi = [Diagnostics.ProcessStartInfo]::new($Cli)
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $psi.RedirectStandardOutput = $psi.RedirectStandardError = $true
    $psi.StandardInputEncoding = $psi.StandardOutputEncoding = $psi.StandardErrorEncoding = $utf8
    $psi.Environment['DUMBAGENT_HOME'] = [IO.Path]::GetFullPath("$dir/home")
    $arguments = @('--workspace', $root, '--json') + $connection
    if ($isEdit) { $arguments += @('--edit', 'chat') } else { $arguments += @('--read-only', 'exec', $prompt) }
    foreach ($argument in $arguments) { $psi.ArgumentList.Add($argument) }
    $child = [Diagnostics.Process]::Start($psi)
    $stderr = $child.StandardError.ReadToEndAsync()
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $score = [ordered]@{
        mode = $Mode; symbol = $Case.symbol; prompt = $prompt; expected = $location
        session = ''; model = ''; status = 'incomplete'; answer = ''; evidence = $false
        attempts = 0; corrections = 0; promptTokens = 0; completionTokens = 0; modelMs = 0
        approved = $false; patched = $false; cargoExit = $null; passed = $false; error = ''
    }
    try {
        if ($isEdit) { $child.StandardInput.WriteLine($prompt) }
        while ($true) {
            $remaining = [int]($TimeoutSeconds * 1000 - $timer.ElapsedMilliseconds)
            $next = $child.StandardOutput.ReadLineAsync()
            if ($remaining -le 0 -or !$next.Wait($remaining)) { throw 'turn timeout' }
            if ($null -eq $next.Result) { break }
            [IO.File]::AppendAllText("$dir/events.jsonl", $next.Result + [Environment]::NewLine, $utf8)
            $event = $next.Result | ConvertFrom-Json -Depth 64
            $score.session = $event.session_id
            switch ($event.type) {
                'model_started' { $score.model = $event.model; $score.attempts++ }
                'model_finished' {
                    $score.promptTokens += $event.prompt_tokens
                    $score.completionTokens += $event.completion_tokens
                    $score.modelMs += $event.elapsed_ms
                }
                'note' { if ($event.text -like '응답을 한 번 교정합니다*') { $score.corrections++ } }
                'approval_requested' {
                    $allow = $isEdit -and !$score.approved -and (Test-ApprovedPatch $event $Broken $root)
                    if ($allow) { $score.approved = $true; $child.StandardInput.WriteLine('y') }
                    else { $child.StandardInput.WriteLine('n') }
                }
                'question_asked' { throw 'unexpected question' }
                'tool_finished' {
                    if ($event.result.success -and $event.name -in @('read_file','search_text') -and
                        $event.result.output.Replace('\','/').Contains($location + ':')) { $score.evidence = $true }
                    if ($event.name -eq 'apply_patch' -and $event.result.success) { $score.patched = $true }
                }
                'answer_ready' { $score.answer = $event.text }
                'turn_ended' { $score.status = $event.status }
            }
            if ($event.type -eq 'turn_ended') { break }
        }
        if ($isEdit -and !$child.HasExited) { $child.StandardInput.WriteLine('/exit') }
        if (!$child.WaitForExit(15000)) { throw 'CLI shutdown timeout' }
        if ($score.status -eq 'success' -and $child.ExitCode -eq 0) {
            if ($isEdit -and $score.approved -and $score.patched -and (Test-ExactProject $root $fixed)) {
                $score.cargoExit = Invoke-Regression $dir $fixed
                $score.passed = $score.cargoExit -eq 0
            } elseif (!$isEdit) {
                $score.passed = $score.evidence -and (Test-ExactProject $root $Broken) -and
                    $score.answer.Replace('\','/') -cmatch ([regex]::Escape($location) + '(?!\d)')
            }
        }
    } catch { $score.error = $_.Exception.Message }
    finally {
        if (!$child.HasExited) { $child.Kill($true); $child.WaitForExit() }
        [IO.File]::WriteAllText("$dir/stderr.log", $stderr.Result, $utf8)
        $child.Dispose()
    }
    $score.elapsedMs = $timer.ElapsedMilliseconds
    return [pscustomobject]$score
}

if (!$SelfTest) {
    $Cli = (Resolve-Path -LiteralPath $Cli).Path
    if ($Runner) {
        $connection = @('--runner', (Resolve-Path -LiteralPath $Runner).Path, '--runner-config', (Resolve-Path -LiteralPath $RunnerConfig).Path)
    } else { $connection = @('--endpoint', $Endpoint) }
    if ($Model) { $connection += @('--model', $Model) }
}

if ($CaseName) { $cases = @($cases | Where-Object symbol -CEQ $CaseName) }
if (!$cases.Count) { throw 'unknown case name' }
Write-Host "평가 기록 $output"
if ($Metadata) { $Metadata | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath "$output/metadata.json" -Encoding utf8 }
foreach ($case in $cases) {
    $broken = $fixed.Replace($case.fixed, $case.broken)
    if ($case.symbol -cnotmatch '^[a-z_]+$' -or $fixed -ceq $broken -or $fixed.IndexOf($case.fixed) -ne $fixed.LastIndexOf($case.fixed)) {
        throw "invalid fixture for $($case.symbol)"
    }
    if ($SelfTest) {
        $root = "$output/verify-$($case.symbol)"
        Initialize-Project $root $broken
        $before = $broken.Split([char]10)
        $after = $fixed.Split([char]10)
        for ($i=0; $i -lt $before.Length -and $before[$i] -ceq $after[$i]; $i++) {}
        $request = [pscustomobject]@{
            risk = 'write'; preview = @('src/lib.rs','--- src/lib.rs','+++ src/lib.rs',('-' + $before[$i]),('+' + $after[$i])) -join [char]10
            call = @{name = 'apply_patch'; args = [pscustomobject]@{path = 'src/lib.rs'; old = $case.broken; new = $case.fixed}}
        }
        if (!(Test-ApprovedPatch $request $broken $root)) { throw "patch rejected: $($case.symbol)" }
        $request.call.args.new = 'unapproved'
        if (Test-ApprovedPatch $request $broken $root) { throw 'unsafe approval' }
        continue
    }
    foreach ($mode in @('Read', 'Edit')) {
        if ($Kind -ne 'All' -and $Kind -ne $mode) { continue }
        $result = Invoke-Case $case $mode $broken
        $result | ConvertTo-Json -Compress | Add-Content -LiteralPath "$output/results.jsonl" -Encoding utf8
        Write-Host "$mode $($case.symbol) $($result.status) passed=$($result.passed)"
        if ($result.status -eq 'incomplete' -and (!$result.session -or $result.error -eq 'turn timeout')) {
            throw "Evaluation interrupted ($mode $($case.symbol)). Check the server and $output before retrying."
        }
    }
}
if ($SelfTest) {
    if ((Invoke-Regression "$output/broken" $source) -eq 0 -or
        !(Select-String -LiteralPath "$output/broken/cargo.log" -SimpleMatch 'key_value' -Quiet)) { throw 'expected key_value to fail' }
    if ((Invoke-Regression "$output/fixed" $fixed) -ne 0) { throw 'fixture regression failed' }
    Write-Host '평가 장치 자체 검증에 통과했습니다. 모델은 호출하지 않았습니다.'
}
