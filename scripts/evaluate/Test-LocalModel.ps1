#Requires -Version 7.2
[CmdletBinding()]
param(
    [string] $Cli = (Join-Path $PSScriptRoot '../../target/debug/dumbagent.exe'),
    [string] $Runner = 'D:\Works\Cpp\DumbRunner\build\media-cuda\DumbRunner.exe',
    [string] $RunnerConfig = 'D:\Works\Cpp\DumbRunner\configs\multimodal.json',
    [ValidateSet('All','Read','Edit')] [string] $Kind = 'All',
    [string] $CaseName,
    [string] $Model,
    [int] $TimeoutSeconds = 300
)
$ErrorActionPreference = 'Stop'
$Cli = (Resolve-Path -LiteralPath $Cli).Path
$Runner = (Resolve-Path -LiteralPath $Runner).Path
$RunnerConfig = (Resolve-Path -LiteralPath $RunnerConfig).Path
$socket = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$socket.Start()
$port = $socket.LocalEndpoint.Port
$socket.Stop()
$endpoint = "http://127.0.0.1:$port"
$start = [Diagnostics.ProcessStartInfo]::new($Runner)
$start.WorkingDirectory = Split-Path -Parent $Runner
$start.CreateNoWindow = $true
$start.UseShellExecute = $false
$start.RedirectStandardOutput = $start.RedirectStandardError = $true
foreach ($arg in @('serve','--host','127.0.0.1','--port',"$port",'--config',$RunnerConfig)) {
    $start.ArgumentList.Add($arg)
}
$timer = [Diagnostics.Stopwatch]::StartNew()
$server = [Diagnostics.Process]::Start($start)
$errors = $server.StandardError.ReadToEndAsync()
try {
    $message = $server.StandardOutput.ReadLineAsync()
    if (!$message.Wait(30000) -or $server.HasExited -or $message.Result -cne "DumbRunner listening on 127.0.0.1:$port") {
        if ($server.HasExited) { Write-Warning $errors.Result }
        throw 'DumbRunner startup failed'
    }
    $remainingLog = $server.StandardOutput.ReadToEndAsync()
    $health = Invoke-RestMethod -NoProxy -MaximumRedirection 0 -Uri "$endpoint/health" -TimeoutSec 5
    if (!$health.ready) { throw 'health check failed' }
    $models = Invoke-RestMethod -NoProxy -MaximumRedirection 0 -Uri "$endpoint/v1/models" -TimeoutSec 5
    $registered = @($models.data | Where-Object { $_.role -eq 'text' -and $_.ready -and (!$Model -or $_.id -ceq $Model) })
    if ($registered.Count -ne 1) { throw 'Select a ready text model' }
    $Model = $registered[0].id
    $metadata = [ordered]@{
        runner = $Runner
        runnerHash = (Get-FileHash -LiteralPath $Runner).Hash
        configHash = (Get-FileHash -LiteralPath $RunnerConfig).Hash
        agentHash = (Get-FileHash -LiteralPath $Cli).Hash
        workingTreeSourceHash = (Get-FileHash -LiteralPath "$PSScriptRoot/../../crates/agent-core/src/source.rs").Hash
        workingTreePromptHash = (Get-FileHash -LiteralPath "$PSScriptRoot/../../crates/agent-core/src/prompt.rs").Hash
        fixtureHash = (Get-FileHash -LiteralPath "$PSScriptRoot/../../tests/fixtures/settings-demo/src/lib.rs").Hash
        casesHash = (Get-FileHash -LiteralPath "$PSScriptRoot/cases.json").Hash
        model = $registered[0]
        started = [DateTimeOffset]::Now.ToString('o')
    }
    $metadata | ConvertTo-Json -Compress -Depth 5 | Write-Host
    & "$PSScriptRoot/Invoke-DumbAgentEvaluation.ps1" -Cli $Cli -Endpoint $endpoint -Model $Model -Kind $Kind -CaseName $CaseName -TimeoutSeconds $TimeoutSeconds -Metadata $metadata
} finally {
    if (!$server.HasExited) { $server.Kill($true); [void]$server.WaitForExit(10000) }
    $server.Dispose()
    Write-Host "평가 시간 $($timer.Elapsed)"
}
