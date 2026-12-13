#Requires -Version 7.2
[CmdletBinding()]
param(
    [switch] $Search,
    [string] $Cli = (Join-Path $PSScriptRoot '../target/debug/dumbagent.exe')
)

$ErrorActionPreference = 'Stop'
$origin = 'http://127.0.0.1:18080'
$deadline = [DateTime]::UtcNow.AddMinutes(3)
do {
    try {
        $response = Invoke-WebRequest -Uri "$origin/" -NoProxy -MaximumRedirection 0 -TimeoutSec 4
        if ($response.StatusCode -eq 200 -and $response.Content -match 'SearXNG') { break }
    } catch {
        if ([DateTime]::UtcNow -ge $deadline) { throw }
    }
    if ([DateTime]::UtcNow -ge $deadline) { throw "SearXNG did not respond at $origin." }
    Start-Sleep -Seconds 2
} while ($true)
Write-Host "SearXNG home responding at $origin"
if (!$Search) { return }

$exe = (Resolve-Path -LiteralPath $Cli).Path
$trial = Join-Path $PSScriptRoot "../target/searxng-test/$([guid]::NewGuid().ToString('N'))"
$project = [IO.Directory]::CreateDirectory((Join-Path $trial 'project')).FullName
$state = [IO.Directory]::CreateDirectory((Join-Path $trial 'state')).FullName
$config = @"
web = true
search_endpoint = "$origin/search"
web_cache_days = 0
"@
Set-Content -LiteralPath (Join-Path $state 'config.toml') -Value $config -Encoding utf8
$previousAgentHome = $env:DUMBAGENT_HOME
try {
    $env:DUMBAGENT_HOME = $state
    Write-Host 'Enter these commands individually and review each outbound request.'
    Write-Host '/tool web_search_diagnose {"query":"Rust reference"}'
    Write-Host '/tool web_search {"query":"Rust 소유권 공식 문서"}'
    & $exe chat --workspace $project --edit
    if ($LASTEXITCODE -ne 0) { throw "DumbAgent failed ($LASTEXITCODE)." }
} finally {
    $env:DUMBAGENT_HOME = $previousAgentHome
}
