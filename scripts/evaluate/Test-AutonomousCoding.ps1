#Requires -Version 7.2
[CmdletBinding()]
param(
    [string]$Cli = (Join-Path $PSScriptRoot '../../target/debug/dumbagent.exe'),
    [string]$Runner = 'D:\Works\Cpp\DumbRunner\build\media-cuda\DumbRunner.exe',
    [string]$RunnerConfig = 'D:\Works\Cpp\DumbRunner\configs\multimodal.json',
    [string]$Model = 'qwen35-small',
    [ValidateSet('All','A01','A02','A03','A04','A05','A06','Unseen')][string]$CaseName = 'All',
    [ValidateRange(30,3600)][int]$TimeoutSeconds=600,
    [switch]$SelfTest,
    [switch]$ReviewChanges,
    [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$CliSha256
)
$ErrorActionPreference='Stop'
if($SelfTest -and $ReviewChanges){throw '모의 평가와 대화형 변경 검토는 함께 사용할 수 없습니다.'}
$binary=(Resolve-Path -LiteralPath $Cli).Path
if (!$CliSha256) { $CliSha256=(Get-FileHash -LiteralPath $binary -Algorithm SHA256).Hash }
$arguments=@('--baseline', $binary, $CliSha256.ToLowerInvariant(), $CaseName, $TimeoutSeconds)
if(!$SelfTest){
    $arguments+=@((Resolve-Path -LiteralPath $Runner).Path,(Resolve-Path -LiteralPath $RunnerConfig).Path,$Model)
    if($ReviewChanges){$arguments+='--review'}
}
& node (Join-Path $PSScriptRoot 'run-holdout2.mjs') @arguments
if($LASTEXITCODE -ne 0){throw "자율 수정 평가 미달 또는 중단. 종료 코드 $LASTEXITCODE"}
