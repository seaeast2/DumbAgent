#Requires -Version 5.1
# User-level opt-in. No setup step calls this script automatically.
[CmdletBinding(SupportsShouldProcess=$true,ConfirmImpact='High')]
param(
    [ValidateSet('Status','Enable','Disable')][string]$Action='Status',
    [string]$Cli=(Join-Path $PSScriptRoot '../target/release/dumbagent.exe'),
    [switch]$Json
)
$ErrorActionPreference='Stop'
if($env:OS -ne 'Windows_NT'){throw 'Windows 사용자별 시작 프로그램만 지원합니다.'}
$startup=[Environment]::GetFolderPath([Environment+SpecialFolder]::Startup)
if(!$startup -or !(Test-Path -LiteralPath $startup -PathType Container)){throw '시작 프로그램 폴더가 없습니다.'}
$file=Join-Path $startup 'DumbAgent schedule worker.lnk'
$description='DumbAgent read-only schedule worker 1'
$exists=Test-Path -LiteralPath $file -PathType Leaf
if ($exists -and ((Get-Item -LiteralPath $file -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw '연결 파일은 변경할 수 없습니다.'
}
$object=New-Object -ComObject WScript.Shell
try{
    $link=$object.CreateShortcut($file)
    if($exists -and ($link.Description -cne $description -or $link.Arguments -cne 'schedule worker' -or
        [IO.Path]::GetFileName($link.TargetPath) -ine 'dumbagent.exe')){
        throw '같은 이름으로 사용자가 만든 바로 가기가 있어 보존했습니다.'
    }
    switch($Action){
        'Enable' {
            if ($env:DUMBAGENT_HOME -and !$WhatIfPreference) { throw '별도 DUMBAGENT_HOME을 사용하는 환경은 로그인 등록을 지원하지 않습니다.' }
            $exe=(Resolve-Path -LiteralPath $Cli).Path
            if([IO.Path]::GetFileName($exe) -ine 'dumbagent.exe'){throw '실행 파일을 확인하세요.'}
            if($exists -and $exe -ine $link.TargetPath){throw '먼저 기존 등록 정보를 확인하고 해제하세요.'}
            if(!$exists -and $PSCmdlet.ShouldProcess("$file -> $exe schedule worker",'현재 사용자 로그인 시 조회 전용 워커 시작')){
                $link.TargetPath=$exe
                $link.Arguments='schedule worker'
                $link.Description=$description
                $link.WorkingDirectory=Split-Path -Parent $exe
                $link.WindowStyle=7
                $link.Save()
            }
        }
        'Disable' {
            if($exists -and $PSCmdlet.ShouldProcess($file,'현재 사용자 워커 시작 등록 해제')){
                Remove-Item -LiteralPath $file
            }
        }
    }
    $result=[pscustomobject]@{
        Registered=(Test-Path -LiteralPath $file -PathType Leaf)
        Shortcut=$file
        Command=if(Test-Path -LiteralPath $file -PathType Leaf){$link.TargetPath}
        LogCommand='dumbagent schedule logs'
        StatusCommand='dumbagent schedule status'
        StopCommand='dumbagent schedule stop'
    }
    if($Json) { $result | ConvertTo-Json -Compress } else { $result }
}finally{
    if($link){[void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($link)}
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($object)
}
