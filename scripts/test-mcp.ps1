#Requires -Version 7.2
param([string]$Cli = (Join-Path $PSScriptRoot '../target/debug/dumbagent.exe'))
$ErrorActionPreference='Stop'
$node=(Get-Command node -CommandType Application | Select-Object -First 1).Source
$scriptPath=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../tests/fixtures/mcp-echo.cjs')).Path
$cliPath=(Resolve-Path -LiteralPath $Cli).Path
$folder=[IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot "../target/mcp-test/$([guid]::NewGuid().ToString('N'))"))
$homePath=[IO.Directory]::CreateDirectory((Join-Path $folder.FullName "data"))
$project=[IO.Directory]::CreateDirectory((Join-Path $folder.FullName "project"))
$oldHome=$env:DUMBAGENT_HOME
try {
    $env:DUMBAGENT_HOME=$homePath.FullName
    if ($scriptPath.Contains("'") -or $node.Contains("'")) { throw "Check paths" }
    $settings=@("[mcp.test]","executable = '$node'","args = ['$scriptPath']")
    $settings | Set-Content -LiteralPath (Join-Path $homePath.FullName 'config.toml') -Encoding utf8
    $call='/tool mcp_call {"server":"test","tool":"echo","arguments":{"text":"요청 확인"}}'
    $psi=[Diagnostics.ProcessStartInfo]::new($cliPath)
    $psi.UseShellExecute=$false
    $psi.CreateNoWindow=$true
    $psi.RedirectStandardInput=$psi.RedirectStandardOutput=$psi.RedirectStandardError=$true
    $psi.StandardInputEncoding=$psi.StandardOutputEncoding=$psi.StandardErrorEncoding=[Text.UTF8Encoding]::new($false)
    foreach ($arg in @('chat','--workspace',$project.FullName,'--edit','--json')) { $psi.ArgumentList.Add($arg) }
    $child=[Diagnostics.Process]::Start($psi)
    $stderr=$child.StandardError.ReadToEndAsync()
    $events=@()
    try {
        $child.StandardInput.WriteLine($call)
        while ($true) {
            $line=$child.StandardOutput.ReadLineAsync()
            if (!$line.Wait(150000) -or !$line.Result) { throw 'CLI timeout or disconnect' }
            $event=$line.Result | ConvertFrom-Json
            $events+=$event
            if ($event.type -eq 'approval_requested') {
                if ($event.risk -ne 'external' -or $event.call.name -ne 'mcp_call' -or $event.call.args.server -ne 'test' -or $event.call.args.tool -ne 'echo' -or !$event.preview.Contains($node)) { throw 'Unexpected approval' }
                $child.StandardInput.WriteLine('y')
            }
            if ($event.type -eq 'turn_ended') { break }
        }
        $child.StandardInput.WriteLine('/exit')
        if(!$child.WaitForExit(30000)){throw 'CLI did not exit'}
    } finally {
        if(!$child.HasExited) { $child.Kill($true); $child.WaitForExit() }
        [IO.File]::WriteAllText((Join-Path $folder.FullName 'stderr.log'),$stderr.Result)
        $child.Dispose()
    }
    $approval=@($events | Where-Object type -eq 'approval_requested')
    $executed=@($events | Where-Object type -eq 'tool_finished')
    if ($approval.Count -ne 1 -or $approval[0].risk -ne 'external' -or $executed.Count -ne 1 -or !$executed[0].result.success) {
        $events | ConvertTo-Json -Depth 8
        throw 'MCP approval or execution failed'
    }
    $output=$executed[0].result.output | ConvertFrom-Json
    if ($output.content[0].text -cne '요청 확인') { throw 'MCP content mismatch' }
    Write-Host 'MCP stdio echo OK'
} finally {
    $env:DUMBAGENT_HOME=$oldHome
}
