#Requires -Version 7.2
[CmdletBinding()]
param(
    [ValidateSet('debug','release')] [string] $Profile = 'release',
    [ValidateRange(1,16)] [int] $Jobs = 2,
    [switch] $Offline,
    [switch] $Window,
    [switch] $BuildOnly,
    [string] $InstallerStage
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path

function Assert-PackageArchitecture([string] $Path) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        if ($reader.ReadUInt16() -ne 0x5A4D) { throw "Missing MZ signature in $Path" }
        $reader.BaseStream.Position = 0x3C
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw "Expected a Windows x64 PE in $Path"
        }
    } finally { $reader.Dispose() }
}

function Write-PackageNotices($Packages, [string] $Path) {
    $out = [IO.StreamWriter]::new($Path, $false, [Text.UTF8Encoding]::new($false))
    try {
        $out.WriteLine('Rust dependencies resolved for Windows x64, including build and test dependencies.')
        $out.WriteLine('License identifiers and notices from local registry packages. Review before redistribution.')
        foreach ($dep in ($Packages | Where-Object source | Sort-Object -Property name,version)) {
            $out.WriteLine()
            $out.WriteLine("=== $($dep.name) $($dep.version) | $($dep.license) ===")
            if (!$dep.source.StartsWith('registry+')) {
                throw "Review non-registry dependency $($dep.name) before packaging"
            }
            $dir = Split-Path -LiteralPath $dep.manifest_path
            $texts = Get-ChildItem -LiteralPath $dir -File | Where-Object {
                $_.Name -match '^(LICEN[CS]E|NOTICE|COPYING|COPYRIGHT)([-_.][A-Za-z0-9_.-]+)?$' -and
                ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0 -and $_.Length -le 512KB
            } | Sort-Object Name
            foreach ($item in $texts) {
                $out.WriteLine("--- $($item.Name) ---")
                $out.WriteLine([IO.File]::ReadAllText($item.FullName))
            }
        }
    } finally { $out.Dispose() }
}

function Write-InstallerPayload([string] $Stage, [string] $Name, [string] $Version, [string[]] $Hashes) {
    # Emit only verified ZIP members, with no checkout or user paths in the script.
    if ($Name -cnotmatch '^[a-zA-Z0-9._+-]+$' -or $Version -cnotmatch '^[0-9][0-9A-Za-z.+-]*$') {
        throw 'Invalid installer name or version'
    }
    $source = "target\package\release\$Name"
    $setup = "$source-Setup.exe"
    $lines = @(
        '#define PackageName "' + $Name + '"'
        '#define AgentVersion "' + $Version + '"'
        '[Files]'
    )
    foreach ($relative in @('SHA256SUMS') + @($Hashes | ForEach-Object { $_.Substring(66) })) {
        $path = $relative.Replace('\', '/')
        if ($path -cnotmatch '^(?:(docs|runner|runner/configs)/)?([A-Za-z0-9][A-Za-z0-9._-]*)$') {
            throw "Unexpected installer path: $relative"
        }
        $folder = if ($Matches[1]) { '\' + $Matches[1].Replace('/', '\') } else { '' }
        $lines += 'Source: "..\' + $source + $folder + '\' + $Matches[2] + '"; DestDir: "{app}' + $folder + '"; Flags: ignoreversion'
    }
    $lines | Set-Content -LiteralPath "$Stage/payload.iss" -Encoding ascii
    $setup | Set-Content -LiteralPath "$Stage/setup.txt" -Encoding ascii
}

Push-Location -LiteralPath $root
try {
    if ($InstallerStage -and ($BuildOnly -or $Profile -ne 'release')) {
        throw 'Installers require a verified release package'
    }
    $Profile = $Profile.ToLowerInvariant()
    $runner = Join-Path $root 'third_party/DumbRunner'
    if (!(Test-Path -LiteralPath "$runner/CMakeLists.txt")) {
        if ($Offline) { throw 'Initialize third_party/DumbRunner before offline packaging' }
        & git submodule update --init -- third_party/DumbRunner
        if ($LASTEXITCODE) { throw 'DumbRunner checkout failed' }
    }
    $pinned = & git rev-parse ':third_party/DumbRunner'
    if ($LASTEXITCODE) { throw 'Missing DumbRunner gitlink' }
    $runnerCommit = & git -C $runner rev-parse HEAD
    if ($LASTEXITCODE -or $runnerCommit -cne $pinned) { throw 'DumbRunner revision mismatch' }
    $runnerChanges = & git -C $runner status --porcelain
    if ($LASTEXITCODE -or $runnerChanges) { throw 'DumbRunner checkout must be clean' }
    if ($Offline -and (!(Test-Path "$runner/.tools/include/json.hpp") -or !(Test-Path "$runner/.tools/include/httplib.h"))) {
        throw 'Prepare the DumbRunner headers before offline packaging'
    }
    & "$runner/scripts/setup-multimodal.ps1" -HeadersOnly
    & "$runner/scripts/build.ps1" -Server -Jobs $Jobs
    $runnerExe = Join-Path $runner 'build/ninja-cpu-server/DumbRunner.exe'
    Assert-PackageArchitecture $runnerExe
    $target = 'x86_64-pc-windows-msvc'
    $metadataArgs = @('metadata','--locked','--format-version','1','--filter-platform',$target)
    if ($Offline) { $metadataArgs += '--offline' }
    $raw = & cargo @metadataArgs
    if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata unavailable' }
    $metadata = $raw | ConvertFrom-Json -AsHashtable
    $version = ($metadata.packages | Where-Object name -eq 'dumbagent-cli').version
    if (!$version -or ($metadata.packages | Where-Object name -eq 'dumbagent-desktop').version -cne $version) {
        throw 'CLI and desktop versions do not match'
    }
    $commit = & git rev-parse HEAD
    if ($LASTEXITCODE -or $commit -notmatch '^[a-f0-9]{40,64}$') { throw 'Missing base revision' }
    $changes = & git status --porcelain=v1 --untracked-files=normal
    if ($LASTEXITCODE) { throw 'Git status failed' }
    $buildArgs = @('build','--locked','--workspace','-j',"$Jobs")
    if ($Profile -ceq 'release') { $buildArgs += '--release' }
    if ($Offline) { $buildArgs += '--offline' }
    & cargo @buildArgs
    if ($LASTEXITCODE -ne 0) { throw 'Workspace build failed' }
    $output = Join-Path $metadata.target_directory $Profile
    $binaries = @('dumbagent.exe','dumbagent-desktop.exe')
    foreach ($exe in $binaries) {
        Assert-PackageArchitecture "$output/$exe"
        $base = [IO.Path]::GetFileNameWithoutExtension($exe)
        Copy-Item -LiteralPath "$output/$exe" -Destination "$output/$base-$version.exe" -Force
        Write-Host "Built $output/$base-$version.exe"
    }
    if ($BuildOnly) {
        [void][IO.Directory]::CreateDirectory("$output/runner/configs")
        [void][IO.Directory]::CreateDirectory("$output/models")
        Copy-Item -LiteralPath $runnerExe -Destination "$output/runner/DumbRunner.exe" -Force
        Copy-Item -LiteralPath 'docs/qwen25-coder-7b.json' -Destination "$output/runner/configs/text.json" -Force
        Write-Host "Built CLI, desktop and CPU text runner in $output"
        return
    }
    $packageRoot = Join-Path $root "target/package/$Profile"
    $name = "DumbAgent-$version-experimental-$Profile-win-x64-$([DateTime]::Now.ToString('yyyyMMdd-HHmmss'))"
    $destination = Join-Path $packageRoot $name
    if (Test-Path -LiteralPath $destination) { throw "Output folder already exists: $destination" }
    [void][IO.Directory]::CreateDirectory($destination)
    $docs = [IO.Directory]::CreateDirectory((Join-Path $destination "docs"))
    foreach ($exe in $binaries) {
        Copy-Item -LiteralPath "$output/$exe" -Destination $destination
    }
    [void][IO.Directory]::CreateDirectory("$destination/runner/configs")
    Copy-Item -LiteralPath $runnerExe -Destination "$destination/runner/DumbRunner.exe"
    Copy-Item -LiteralPath 'docs/qwen25-coder-7b.json' -Destination "$destination/runner/configs/text.json"
    Copy-Item -LiteralPath 'docs/runner-notices.txt' -Destination "$destination/runner/"
    Copy-Item -LiteralPath 'README.md' -Destination $destination
    foreach ($file in @('docs/dumbagent-development-plan.md','docs/dumbagent-follow-up-development-plan.md',
        'docs/dumbagent-deferred-acceptance-plan.md',
        'docs/follow-up-status.md','docs/implementation-status.md','docs/m12-web.md',
        'docs/qwen35-9b-cpu.example.json','docs/windows-package.md')) {
        if ((Get-Item -LiteralPath $file).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Refusing linked documentation file $file"
        }
        Copy-Item -LiteralPath $file -Destination $docs.FullName
    }
    foreach ($report in Get-ChildItem -LiteralPath 'docs' -Filter '*-results.md' -File) {
        if ($report.Name -cnotmatch '^[a-z0-9-]+-results\.md$' -or ($report.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Unexpected results file name or link'
        }
        Copy-Item -LiteralPath $report.FullName -Destination $docs.FullName
    }
    foreach ($required in @('m8-results.md','m9-results.md','m10-results.md')) {
        if (!(Test-Path -LiteralPath (Join-Path $docs.FullName $required) -PathType Leaf)) {
            throw "Missing required report $required"
        }
    }
    [ordered]@{
        product = 'DumbAgent'
        version = $version
        profile = $Profile
        target = $target
        base_commit = $commit
        uncommitted_changes = [bool]$changes
        lockfile_sha256 = (Get-FileHash -LiteralPath 'Cargo.lock' -Algorithm SHA256).Hash
        built_utc = [DateTime]::UtcNow.ToString('o')
        distribution = 'experimental'
        release_accepted = $false
        signed_by_this_build = $false
        runner_bundled = $true
        runner_commit = $runnerCommit
        models_bundled = $false
        runner_compatibility = 'docs/m8-results.md'
        guide = 'docs/windows-package.md'
    } | ConvertTo-Json | Set-Content -LiteralPath "$destination/build.json" -Encoding utf8
    Write-PackageNotices $metadata.packages "$destination/THIRD_PARTY_NOTICES.txt"
    $hashes = Get-ChildItem -File -Recurse -LiteralPath $destination | Sort-Object FullName | ForEach-Object {
        "$((Get-FileHash -Algorithm SHA256 -LiteralPath $_.FullName).Hash)  $([IO.Path]::GetRelativePath($destination,$_.FullName))"
    }
    $hashes | Set-Content -LiteralPath "$destination/SHA256SUMS" -Encoding ascii
    $archive = "$destination.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory($destination,$archive,[IO.Compression.CompressionLevel]::Optimal,$true)
    $digest = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    & "$PSScriptRoot/test-package-windows.ps1" -Archive $archive -Sha256 $digest -Window:$Window
    "$digest  $name.zip" | Set-Content -LiteralPath "$archive.sha256" -Encoding ascii
    if ($InstallerStage) {
        Write-InstallerPayload $InstallerStage $name $version $hashes
    }
    Get-FileHash -LiteralPath $archive | Format-List
} finally {
    Pop-Location
}
