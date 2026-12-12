#Requires -Version 7.2
[CmdletBinding()]
param(
    [ValidateSet('debug','release')] [string] $Profile = 'release',
    [ValidateRange(1,16)] [int] $Jobs = 2,
    [switch] $Offline
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Push-Location -LiteralPath $root
try {
    $buildArgs = @('build','--locked','--workspace','-j',"$Jobs")
    if ($Profile -ceq 'release') { $buildArgs += '--release' }
    if ($Offline) { $buildArgs += '--offline' }
    & cargo @buildArgs
    if ($LASTEXITCODE -ne 0) { throw 'Workspace build failed' }
    $packageRoot = Join-Path $root "target/package/$Profile"
    $name = "DumbAgent-$Profile-win-x64-$([DateTime]::Now.ToString('yyyyMMdd-HHmmss'))"
    $destination = Join-Path $packageRoot $name
    if (Test-Path -LiteralPath $destination) { throw "Output folder already exists: $destination" }
    [void][IO.Directory]::CreateDirectory($destination)
    $docs = [IO.Directory]::CreateDirectory((Join-Path $destination "docs"))
    foreach ($file in @("target/$Profile/dumbagent.exe","target/$Profile/dumbagent-desktop.exe","README.md")) {
        Copy-Item -LiteralPath $file -Destination $destination
    }
    foreach ($file in @('docs/dumbagent-development-plan.md','docs/implementation-status.md','docs/qwen35-9b-cpu.example.json')) {
        Copy-Item -LiteralPath $file -Destination $docs.FullName
    }
    $hashes = Get-ChildItem -File -Recurse -LiteralPath $destination | Sort-Object FullName | ForEach-Object {
        "$((Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash)  $([IO.Path]::GetRelativePath($destination,$_.FullName))"
    }
    $hashes | Set-Content -LiteralPath "$destination/SHA256SUMS" -Encoding ascii
    $archive = "$destination.zip"
    Compress-Archive -LiteralPath $destination -DestinationPath $archive
    Get-FileHash -LiteralPath $archive | Format-List
} finally {
    Pop-Location
}
