#Requires -Version 7.2
# Join an independently pinned ZIP to the original model runs. Neither the
# packaged executables nor code from the evaluated projects is executed here.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Archive,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{64}$')][string] $Sha256,
    [Parameter(Mandatory)][string] $PublicRun,
    [Parameter(Mandatory)][string] $SymbolRun,
    [Parameter(Mandatory)][string] $UnseenRun
)
$ErrorActionPreference = 'Stop'
$path = (Resolve-Path -LiteralPath $Archive).Path
$root = [IO.Path]::GetFileNameWithoutExtension($path)
$stream = [IO.File]::OpenRead($path)
try {
    $digest = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
    if ($digest -ne $Sha256) { throw 'ZIP digest mismatch' }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read, $true)
    try {
        $members = [Collections.Generic.Dictionary[string,IO.Compression.ZipArchiveEntry]]::new([StringComparer]::OrdinalIgnoreCase)
        foreach ($entry in $zip.Entries) {
            $name = $entry.FullName.Replace('\','/')
            if (!$name.StartsWith("$root/",[StringComparison]::Ordinal)) { throw 'Unexpected ZIP root' }
            $relative = $name.Substring($root.Length + 1)
            if ($relative -cnotmatch '^(docs/)?[A-Za-z0-9_-][A-Za-z0-9_.-]*$' -or
                !$members.TryAdd($relative, $entry)) { throw 'Unexpected or duplicate package path' }
        }
        $texts = @{}
        foreach ($key in 'SHA256SUMS','build.json') {
            $entry = $members[$key]
            if (!$entry -or $entry.Length -gt 64KB) { throw "Missing or oversized $key" }
            $reader = [IO.StreamReader]::new($entry.Open())
            try { $texts[$key] = $reader.ReadToEnd() } finally { $reader.Dispose() }
        }
        $build = $texts['build.json'] | ConvertFrom-Json
        if ($build.product -cne 'DumbAgent' -or $build.target -cne 'x86_64-pc-windows-msvc' -or
            $build.profile -cne 'release' -or $build.distribution -cne 'experimental' -or
            $build.release_accepted -isnot [bool] -or $build.release_accepted) {
            throw 'Expected an experimental Windows x64 release build'
        }
        $hashes = @{}
        foreach ($line in ($texts['SHA256SUMS'].TrimEnd() -split '\r?\n')) {
            if ($line -cnotmatch '^([A-F0-9]{64})  (.+)$') { throw 'Invalid package manifest' }
            $expected = $Matches[1]
            $key = $Matches[2].Replace('\','/')
            $entry = $members[$key]
            if (!$entry -or $key -eq 'SHA256SUMS' -or $hashes.ContainsKey($key) -or
                $entry.FullName.Replace('\','/') -cne "$root/$key") { throw 'Unexpected manifest entry' }
            $payload = $entry.Open()
            try { $actual = (Get-FileHash -InputStream $payload -Algorithm SHA256).Hash }
            finally { $payload.Dispose() }
            if ($actual -cne $expected) { throw "Payload digest mismatch for $key" }
            $hashes[$key] = $actual
        }
        if ($hashes.Count + 1 -ne $members.Count -or !$hashes['dumbagent.exe'] -or !$hashes['dumbagent-desktop.exe']) {
            throw 'Incomplete package manifest'
        }
    } finally { $zip.Dispose() }
} finally { $stream.Dispose() }

$public = (Resolve-Path -LiteralPath $PublicRun).Path
$symbols = (Resolve-Path -LiteralPath $SymbolRun).Path
$unseen = (Resolve-Path -LiteralPath $UnseenRun).Path
$metadata = Get-Content -LiteralPath (Join-Path $unseen 'metadata.json') -Raw | ConvertFrom-Json
if ($metadata.cli -ne $hashes['dumbagent.exe']) { throw 'Different CLI in package and model run' }
$raw = & node (Join-Path $PSScriptRoot 'audit-coding.mjs') $public $symbols $unseen
$status = $LASTEXITCODE
if (!$raw) { throw 'Model evidence audit failed' }
$result = $raw | ConvertFrom-Json
if ($result.cli -ne $hashes['dumbagent.exe'] -or $result.codingCriteriaMet -isnot [bool] -or
    $status -ne [int](!$result.codingCriteriaMet)) { throw 'Inconsistent model evidence' }
[ordered]@{
    archive = "$root.zip"; archiveSha256 = $digest; payloadCount = $hashes.Count
    cli = $result.cli; desktop = $hashes['dumbagent-desktop.exe'].ToLowerInvariant()
    version = $build.version; baseCommit = $build.base_commit; uncommittedChanges = $build.uncommitted_changes
    model = $result.model; runner = $metadata.runner; config = $metadata.config; fixture = $metadata.fixture
    publicRun = (Split-Path $public -Leaf); symbolRun = (Split-Path $symbols -Leaf); unseenRun = (Split-Path $unseen -Leaf)
    publicCompleted = $result.public.completed; symbols = $result.symbols; unseenCompleted = $result.unseen.completed
    codingCriteriaMet = $result.codingCriteriaMet; releaseAccepted = $build.release_accepted
} | ConvertTo-Json -Depth 4
exit $status
