#Requires -Version 7.2
# Run from a developer shell with cargo, clippy, rustfmt, node and git in PATH.
[CmdletBinding()]
param(
    [ValidateRange(1,16)] [int] $Jobs = 2,
    [switch] $Offline,
    [switch] $SkipLint,
    [switch] $Window,
    [switch] $LocalRunner,
    [switch] $PublicPage
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$oldCli = $env:DUMBAGENT_TEST_CLI
$oldNode = $env:DUMBAGENT_TEST_NODE
$oldOffline = $env:CARGO_NET_OFFLINE

function Invoke-CheckedCargo {
    if ($args.Count -eq 0) { throw 'Cargo subcommand required' }
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "Failed to run cargo $args" }
}

Push-Location -LiteralPath $root
try {
    if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
    if (!$SkipLint) {
        Invoke-CheckedCargo fmt --all --check
        Invoke-CheckedCargo clippy --workspace --all-targets --locked -j $Jobs '--' -D warnings
    }
    $tree = Invoke-CheckedCargo tree --locked -p dumbagent-cli
    if ($tree | Select-String 'gpui') { throw 'CLI dependency violation' }
    Invoke-CheckedCargo build --workspace --locked -j $Jobs
    Invoke-CheckedCargo test --workspace --locked --no-fail-fast -j $Jobs
    $env:DUMBAGENT_TEST_CLI = (Resolve-Path -LiteralPath 'target/debug/dumbagent.exe').Path
    $env:DUMBAGENT_TEST_NODE = (Get-Command node -CommandType Application | Select-Object -First 1).Source
    Invoke-CheckedCargo test --locked -p dumbagent-desktop -j $Jobs desktop_mcp_cli_resume '--' --ignored
    & "$PSScriptRoot/test-mcp.ps1" -Cli $env:DUMBAGENT_TEST_CLI
    & "$PSScriptRoot/test-coding-turn.ps1" -Cli $env:DUMBAGENT_TEST_CLI -TimeoutSeconds 360
    & "$PSScriptRoot/evaluate/Invoke-DumbAgentEvaluation.ps1" -SelfTest
    if ($Window) {
        $probe = Start-Process -FilePath "$root/target/debug/dumbagent-desktop.exe" -ArgumentList '--smoke-test' -PassThru -Wait -WindowStyle Hidden
        if ($probe.ExitCode -ne 0) { throw "Window smoke test failed with exit code $($probe.ExitCode)" }
    }
    if ($LocalRunner) {
        Invoke-CheckedCargo test --locked -p dumbagent-runner -j $Jobs real_runner_start_attach_diagnose_and_shutdown '--' --ignored
        & "$PSScriptRoot/test-local-chat.ps1" -Cli $env:DUMBAGENT_TEST_CLI
    }
    if ($PublicPage) {
        & "$PSScriptRoot/test-web.ps1" -Cli $env:DUMBAGENT_TEST_CLI
    }
    Write-Output 'DumbAgent verification complete'
} finally {
    $env:DUMBAGENT_TEST_CLI = $oldCli
    $env:DUMBAGENT_TEST_NODE = $oldNode
    $env:CARGO_NET_OFFLINE = $oldOffline
    Pop-Location
}
