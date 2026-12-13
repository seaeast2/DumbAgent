#Requires -Version 7.2
# Non-elevated pwsh -STA. Owns a single WPF window and launches only a local
# runtime test. Observation only unless -Actions is explicitly selected.
[CmdletBinding()]
param(
    [string] $TestBinary,
    [ValidateRange(5,120)] [int] $TimeoutSeconds = 35,
    [switch] $Offline,
    [switch] $Actions
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or [Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    throw 'Windows 데스크톱에서 pwsh -STA로 실행하세요.'
}
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if (!$TestBinary) {
    Push-Location -LiteralPath $root
    try {
        $options = @('test','-p','dumbagent-runtime','--locked','--lib','--no-run','--message-format=json','--jobs','2')
        if ($Offline) { $options += '--offline' }
        $compiled = & cargo @options
        if ($LASTEXITCODE) { throw '런타임 시험 빌드 실패' }
        $TestBinary = $compiled | ForEach-Object { $_ | ConvertFrom-Json } |
            Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'dumbagent_runtime' -and $_.profile.test -and $_.executable } |
            Select-Object -First 1 -ExpandProperty executable
    } finally {
        Pop-Location
    }
}
if (!$TestBinary) { throw '런타임 시험 실행 파일을 찾을 수 없습니다.' }
$exe = (Resolve-Path -LiteralPath $TestBinary).Path
if ([IO.Path]::GetFileName($exe) -notmatch '^dumbagent_runtime-[a-f0-9]+\.exe$') {
    throw 'dumbagent-runtime의 Rust 시험 실행 파일을 지정하세요.'
}
Add-Type -AssemblyName PresentationFramework
$nonce = [Guid]::NewGuid().ToString('N')
$window = [Windows.Window]::new()
$window.Title = 'DumbAgent · UIA 관찰 시험'
$window.Width = 420
$window.Height = 240
$window.ShowActivated = $Actions.IsPresent
$window.WindowStartupLocation = [Windows.WindowStartupLocation]::CenterScreen
$layout = [Windows.Controls.StackPanel]::new()
$layout.Margin = 18
$list = [Windows.Controls.ListBox]::new()
$item = [Windows.Controls.ListBoxItem]::new()
$item.Focusable = $true
$item.Content = 'NeverReadThis · 관찰 전용 시험 항목'
[Windows.Automation.AutomationProperties]::SetAutomationId($item,"demo_item_$nonce")
[void]$list.Items.Add($item)
if ($Actions) {
    $window.Title = 'DumbAgent · 임시 목록 선택과 한 줄 스크롤 시험'
    $second = [Windows.Controls.ListBoxItem]::new()
    $second.Content = 'NeverReadThis · 시험 항목 2'
    [Windows.Automation.AutomationProperties]::SetAutomationId($second,"demo_second_$nonce")
    [void]$list.Items.Add($second)
    $counts = @{ Focus = 0; Select = 0 }
    $item.Add_GotKeyboardFocus({ $counts.Focus++ })
    $second.Add_Selected({ $counts.Select++ })
    # WPF normally scrolls a child ScrollViewer. Expose an actual SB_VERT
    # position on this fixture's top-level HWND, as desktop_scroll requires.
    if (!('DumbAgentScrollFixture' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public sealed class DumbAgentScrollFixture {
    [StructLayout(LayoutKind.Sequential)]
    struct Info { public uint size, mask; public int min, max; public uint page; public int pos, track; }
    [DllImport("user32.dll")]
    static extern int SetScrollInfo(IntPtr window, int bar, ref Info info, bool redraw);
    readonly IntPtr owner;
    public int Received { get; private set; }
    public int Position { get; private set; }
    public DumbAgentScrollFixture(IntPtr window) {
        owner = window;
        Update(4);
    }
    void Update(int position) {
        var info = new Info { size = (uint)Marshal.SizeOf<Info>(), mask = 7, max = 20, page = 3, pos = position };
        Position = SetScrollInfo(owner, 1, ref info, true);
    }
    public IntPtr OnMessage(IntPtr hwnd, int msg, IntPtr w, IntPtr l, ref bool handled) {
        if (hwnd == owner && msg == 0x115 && l == IntPtr.Zero) {
            Received++;
            if (w == new IntPtr(1)) Update(Position + 1);
            handled = true;
        }
        return IntPtr.Zero;
    }
}
'@
    }
}
$hidden = [Windows.Controls.PasswordBox]::new()
[Windows.Automation.AutomationProperties]::SetAutomationId($hidden,"demo_restricted_$nonce")
$hidden.Password = 'NeverReadThis'
[void]$layout.Children.Add($list)
[void]$layout.Children.Add($hidden)
$window.Content = $layout
$process = $null
$timer = [Windows.Threading.DispatcherTimer]::new()
$frame = [Windows.Threading.DispatcherFrame]::new()
try {
    $window.Show()
    $helper = [Windows.Interop.WindowInteropHelper]::new($window)
    if ($Actions) {
        $tracker = [DumbAgentScrollFixture]::new($helper.Handle)
        if ($tracker.Position -ne 4) { throw '시험 창 스크롤 초기화 실패' }
        $source = [Windows.Interop.HwndSource]::FromHwnd($helper.Handle)
        $hook = [Windows.Interop.HwndSourceHook]$tracker.OnMessage
        $source.AddHook($hook)
    }
    $window.UpdateLayout()
    $window.Dispatcher.Invoke([Action]{},[Windows.Threading.DispatcherPriority]::ApplicationIdle)
    $info = [Diagnostics.ProcessStartInfo]::new($exe)
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    if ($Actions) {
        if (!$window.IsActive) { throw '시험 창이 전경에 없어 조작을 시작하지 않습니다.' }
        $info.ArgumentList.Add('desktop_actions::wpf_tests::controlled_window_actions')
        $info.Environment['DUMBAGENT_HOME'] = Join-Path ([IO.Path]::GetTempPath()) "DumbAgent-uia-$nonce/home"
    } else {
        $info.ArgumentList.Add('desktop_actions::tests::wpf_observation_without_input')
    }
    $info.ArgumentList.Add('--ignored')
    $info.ArgumentList.Add('--exact')
    $info.ArgumentList.Add('--nocapture')
    $info.Environment['DUMBAGENT_TEST_WPF_HWND'] = $helper.Handle.ToInt64().ToString()
    $info.Environment['DUMBAGENT_TEST_WPF_PID'] = $PID.ToString()
    $info.Environment['DUMBAGENT_TEST_WPF_HOST'] = [Environment]::ProcessPath
    $info.Environment['DUMBAGENT_TEST_WPF_NONCE'] = $nonce
    $process = [Diagnostics.Process]::Start($info)
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    $elapsed = [Diagnostics.Stopwatch]::StartNew()
    $timer.Interval = [TimeSpan]::FromMilliseconds(80)
    $timer.Add_Tick({
        if ($process.HasExited -or !$window.IsVisible -or ($Actions -and !$window.IsActive) -or $elapsed.Elapsed.TotalSeconds -gt $TimeoutSeconds) {
            $frame.Continue = $false
        }
    })
    $timer.Start()
    [Windows.Threading.Dispatcher]::PushFrame($frame)
    if (!$process.HasExited) { throw '시험 창 종료, 전경 이탈 또는 제한 시간 초과' }
    $log = $stdout.GetAwaiter().GetResult()
    $details = $stderr.GetAwaiter().GetResult()
    if ($log.Contains('NeverReadThis') -or $details.Contains('NeverReadThis')) {
        throw '시험 표시 문자열이 출력에 포함됐습니다.'
    }
    Write-Output $log
    if ($process.ExitCode -ne 0 -or $log -notmatch '1 passed') {
        throw "UIA 시험 실패 $details"
    }
    if ($Actions) {
        if ($counts.Focus -ne 1 -or $counts.Select -ne 1 -or !$second.IsSelected -or
            $tracker.Received -ne 1 -or $tracker.Position -ne 5) {
            throw "시험 창 결과 불일치 focus=$($counts.Focus), select=$($counts.Select), scroll=$($tracker.Received), position=$($tracker.Position)"
        }
        Write-Output $details
        Write-Output 'WPF confirmed focus=1 selection=1 scroll=1 position=4->5'
    }
} finally {
    $timer.Stop()
    if ($window.IsVisible) { $window.Close() }
    if ($process) {
        if (!$process.HasExited) { $process.Kill($true); $process.WaitForExit() }
        $process.Dispose()
    }
}
