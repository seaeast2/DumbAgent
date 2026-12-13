#Requires -Version 7.2
# Never register anything on this machine. Exercise the production handler
# with the Startup-path lookup substituted by a private fixture directory.
[CmdletBinding()]
param([string]$Cli = (Join-Path $PSScriptRoot '../target/debug/dumbagent.exe'))
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $Cli).Path
if ([IO.Path]::GetFileName($exe) -ine 'dumbagent.exe') { throw 'A local DumbAgent build is required' }
$source=Get-Content -LiteralPath (Join-Path $PSScriptRoot 'schedule-login.ps1') -Raw -Encoding utf8
$selector='$startup=[Environment]::GetFolderPath([Environment+SpecialFolder]::Startup)'
if ([regex]::Matches($source,[regex]::Escape($selector)).Count -ne 1) { throw 'Review the startup path adapter' }
$fixture=$source.Replace($selector,'$startup=$PSScriptRoot')
if ($fixture -match 'SpecialFolder|GetFolderPath|shell:startup') { throw 'Unsafe fixture' }
$base=[IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../target/mock-login'))
$directory=(New-Item -ItemType Directory -Path (Join-Path $base ([guid]::NewGuid().ToString('N'))) -Force).FullName
if ((Split-Path $directory -Parent) -ne $base) { throw 'Invalid test folder' }
$script=Join-Path $directory 'fixture.ps1'
Set-Content -LiteralPath $script -Value $fixture -Encoding utf8BOM
$homeBefore=$env:DUMBAGENT_HOME
try {
    $env:DUMBAGENT_HOME=$null
    $initial=& $script -Action Status -Cli $exe -Confirm:$false
    if ($initial.Registered -or (Split-Path $initial.Shortcut -Parent) -ne $directory) { throw 'Unexpected target' }
    $active=& $script -Action Enable -Cli $exe -Confirm:$false
    if (!$active.Registered -or $active.Command -ine $exe) { throw 'Test shortcut missing' }
    $first=(Get-FileHash -LiteralPath $initial.Shortcut).Hash
    $null=& $script -Action Enable -Cli $exe -Confirm:$false
    if ((Get-FileHash -LiteralPath $initial.Shortcut).Hash -ne $first) { throw 'Duplicate registration' }
    $disabled=& $script -Action Disable -Cli $exe -Confirm:$false
    if ($disabled.Registered -or (Test-Path -LiteralPath $initial.Shortcut)) { throw 'Temporary shortcut remained' }
    $env:DUMBAGENT_HOME=$directory
    $denied=$false
    try { $null=& $script -Action Enable -Cli $exe -Confirm:$false } catch { $denied=$_.Exception.Message.Contains('DUMBAGENT_HOME') }
    if (!$denied -or (Test-Path -LiteralPath $initial.Shortcut)) { throw 'Nondefault account registration was not rejected' }
    'PASS temporary folder only, enable, repeat, disable, custom home rejection. No startup or login changes.'
} finally { $env:DUMBAGENT_HOME=$homeBefore }
