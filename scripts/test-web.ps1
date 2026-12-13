#Requires -Version 7.2
# Opt-in network integration check. Only the public example page may be requested.
[CmdletBinding()]
param([string] $Cli = (Join-Path $PSScriptRoot '../target/debug/dumbagent.exe'))
$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Cli).Path
$url = 'https://example.org/'
$root = Join-Path $PSScriptRoot "../target/web-test/$([guid]::NewGuid().ToString('N'))"
$state = [IO.Directory]::CreateDirectory((Join-Path $root 'state'))
$project = [IO.Directory]::CreateDirectory((Join-Path $root 'project'))
'web = true' | Set-Content -LiteralPath (Join-Path $state.FullName 'config.toml') -Encoding utf8
$start = [Diagnostics.ProcessStartInfo]::new($exe)
$start.Environment['DUMBAGENT_HOME'] = $state.FullName
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $start.RedirectStandardOutput = $start.RedirectStandardError = $true
$start.StandardInputEncoding = $start.StandardOutputEncoding = $start.StandardErrorEncoding = [Text.UTF8Encoding]::new($false)
foreach ($arg in @('chat','--json','--edit','--workspace',$project.FullName)) { $start.ArgumentList.Add($arg) }
$process = [Diagnostics.Process]::Start($start)
$stderr = $process.StandardError.ReadToEndAsync()
$approved = $false
$page = $null
try {
    $process.StandardInput.WriteLine('/tool fetch_url {"url":"https://example.org/"}')
    while ($true) {
        $read = $process.StandardOutput.ReadLineAsync()
        if (!$read.Wait(150000) -or !$read.Result) { throw 'Web check timeout or disconnect' }
        $e = $read.Result | ConvertFrom-Json
        switch ($e.type) {
            'approval_requested' {
                if ($approved -or $e.risk -cne 'network' -or $e.call.name -cne 'fetch_url' -or
                    $e.call.args.url -cne $url -or $e.call.args.PSObject.Properties.Name.Count -ne 1 -or
                    !$e.preview.Contains($url)) { throw 'Unexpected approval target' }
                $approved = $true
                $process.StandardInput.WriteLine('y')
            }
            'tool_finished' {
                if (!$approved -or !$e.result.success) { throw "Web check failed. $($e.result.output)" }
                $page = $e.result.output | ConvertFrom-Json
            }
            'question_asked' { throw 'Unexpected question' }
        }
        if ($e.type -eq 'turn_ended') { break }
    }
    $process.StandardInput.WriteLine('/exit')
    if (!$process.WaitForExit(30000) -or $process.ExitCode -ne 0 -or $e.status -cne 'success') { throw 'CLI failure' }
    # The extracted paragraphs may omit the heading. sha256 describes the raw
    # response body, so it cannot be recomputed from the extracted paragraphs.
    if ($page.source -cne $url -or !$page.retrieved_at -or $page.source_type -cne 'original' -or
        $page.truncated -or $page.sha256 -cnotmatch '^[0-9a-f]{64}$' -or
        $page.content -notmatch 'documentation examples|illustrative examples in documents') {
        throw 'Unexpected source, body hash or page content'
    }
    Write-Host "Public HTTPS retrieval OK $($page.source) $($page.retrieved_at)"
} finally {
    if (!$process.HasExited) { $process.Kill($true); $process.WaitForExit() }
    if ($stderr.Result) { [IO.File]::WriteAllText((Join-Path $root 'stderr.log'), $stderr.Result) }
    $process.Dispose()
}
