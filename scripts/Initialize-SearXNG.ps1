#Requires -Version 7.2
[CmdletBinding()]
param(
    [string] $Distribution = 'Ubuntu',
    [switch] $DockerRoot,
    [string] $DockerSocket = '/var/run/docker.sock',
    [switch] $StartWslDocker
)

$ErrorActionPreference = 'Stop'
$installer = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../infra/searxng/initialize.sh')).Path
$wslArgs = @('--distribution', $Distribution)
if ($DockerRoot) { $wslArgs += @('--user', 'root') }
$wslInstaller = & wsl.exe @wslArgs --exec wslpath -a -u $installer
if ($LASTEXITCODE -ne 0 -or !$wslInstaller) {
    throw "Cannot locate the installer in WSL distribution '$Distribution'."
}
$wslInstaller = $wslInstaller.Trim()
$restoreMode = 'standard'

if ($StartWslDocker) {
    if (!$DockerRoot -or ($PSBoundParameters.ContainsKey('DockerSocket') -and $DockerSocket -ne '/run/dumbagent-docker.sock')) {
        throw '-StartWslDocker requires -DockerRoot and uses /run/dumbagent-docker.sock.'
    }
    $DockerSocket = '/run/dumbagent-docker.sock'
    $serverHost = "unix://$DockerSocket"
    & wsl.exe @wslArgs --exec bash -c 'docker --host "$1" info >/dev/null 2>&1' probe $serverHost
    if ($LASTEXITCODE -ne 0) {
        $start = [Diagnostics.ProcessStartInfo]::new('wsl.exe')
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $startupScript = $wslInstaller -replace '/initialize\.sh$', '/start-local-docker.sh'
        foreach ($value in ($wslArgs + @('--exec', 'bash', $startupScript))) {
            $start.ArgumentList.Add($value)
        }
        $daemon = [Diagnostics.Process]::Start($start)
        try {
            $deadline = [DateTime]::UtcNow.AddMinutes(2)
            do {
                if ($daemon.HasExited) {
                    throw "WSL Docker startup exited ($($daemon.ExitCode)). Check the WSL SearXNG data directory's dockerd.log."
                }
                Start-Sleep -Seconds 2
                & wsl.exe @wslArgs --exec bash -c 'docker --host "$1" info >/dev/null 2>&1' probe $serverHost
                if ($LASTEXITCODE -eq 0) { break }
                if ([DateTime]::UtcNow -ge $deadline) { throw 'Timed out waiting for the WSL Docker API.' }
            } while ($true)
        } finally {
            $daemon.Dispose()
        }
        $restoreMode = 'restart-restored'
    }
}
& wsl.exe @wslArgs --exec bash $wslInstaller $DockerSocket $restoreMode
if ($LASTEXITCODE -ne 0) { throw "SearXNG setup in WSL failed ($LASTEXITCODE)." }

& (Join-Path $PSScriptRoot 'Test-SearXNG.ps1')
