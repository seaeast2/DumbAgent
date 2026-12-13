#Requires -Version 7.2
# Local draft only. Does not open a URL, launch a CLI or read project contents.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Product,
    [string]$Version,
    [Parameter(Mandatory)][string]$Topic,
    [string]$Workspace=(Get-Location).Path,
    [switch]$Review
)
$ErrorActionPreference='Stop'
$project=Get-Item -LiteralPath $Workspace -Force
if(!$project.PSIsContainer -or $project.PSProvider.Name -ne 'FileSystem'){throw '프로젝트 폴더를 지정하세요.'}
function Confirm-PublicSearchText([string]$Text){
    if([string]::IsNullOrWhiteSpace($Text) -or [Text.Encoding]::UTF8.GetByteCount($Text) -gt 256 -or
       $Text -notmatch '^[\p{L}\p{M}\p{Nd} .+#-]+\z' -or $Text.Contains('..') -or
       $Text -match '(?i)(?:\b(?:token|secret|password|bearer|exception|traceback|panic|authorization|apikey|error)\b|stack trace|api[- ]key|로그인|비밀번호|인증키|sk-|ghp-|[a-z0-9]{28,})' -or
       ($project.Name.Length -gt 0 -and $Text.Contains($project.Name,[StringComparison]::OrdinalIgnoreCase))){
        throw '프로젝트명·경로·코드·로그·인증값 없이 공개 제품명과 짧은 주제만 사용하세요.'
    }
}
if($Version -and $Version -notmatch '^v?[0-9]+(?:\.[0-9]+){0,3}(?:-(?:alpha|beta|rc)[0-9]*)?\z'){
    throw '공개 버전 번호만 지정하세요.'
}
Confirm-PublicSearchText $Product
Confirm-PublicSearchText $Topic
$query=(@($Product,$Version,$Topic)|Where-Object {$_}|ForEach-Object {$_.Trim()}) -join ' '
Confirm-PublicSearchText $query
if($Review){
    Write-Host "전송 전 로컬 초안  $query"
    $query=Read-Host '최종 공개 검색어를 입력하세요. 비워 두면 취소합니다'
    if([string]::IsNullOrWhiteSpace($query)){return}
    Confirm-PublicSearchText $query
}
'/tool web_search '+(@{query=$query}|ConvertTo-Json -Compress)
