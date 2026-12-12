#Requires -Version 7.2
[CmdletBinding()]
param(
    [string]$Cli = (Join-Path $PSScriptRoot '../target/debug/dumbagent.exe'),
    [ValidateRange(10, 900)][int]$TimeoutSeconds = 180
)

$ErrorActionPreference = 'Stop'
$node = (Get-Command node -CommandType Application | Select-Object -First 1).Source
$scenario = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../tests/fixtures/coding-turn/model.mjs')).Path
$binary = (Resolve-Path -LiteralPath $Cli).Path
$PSNativeCommandUseErrorActionPreference = $false
& $node $scenario $binary $TimeoutSeconds
if ($LASTEXITCODE -ne 0) { throw "M3 한 턴 검증 실패 (종료 코드 $LASTEXITCODE)" }
