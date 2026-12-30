# For a new disposable Windows x64 user with the system WebView2 runtime.
# Run from the repo root. The flag is mandatory because this tests HKCU setup.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$ExpectedSHA256,
    [switch]$DisposableVM,
    [switch]$Attended
)
$ErrorActionPreference = "Stop"
if (!$DisposableVM -or ![Environment]::Is64BitProcess) { throw "Use 64-bit PowerShell in a disposable VM" }
$Installer = (Resolve-Path -LiteralPath $Installer).Path
if ((Get-FileHash -LiteralPath $Installer -Algorithm SHA256).Hash -ne $ExpectedSHA256) { throw "Wrong installer" }
$install = Join-Path $env:LOCALAPPDATA "Programs\Zoop"
$reg = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Zoop"
$shortcut = Join-Path ([Environment]::GetFolderPath("Programs")) "Zoop.lnk"
$usual = Join-Path $env:APPDATA "Zoop Lab"
foreach ($item in @($install, $reg, $shortcut, $usual)) {
    if (Test-Path -LiteralPath $item) { throw "Existing Lab installation. Use a clean snapshot." }
}
$root = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$exe = Join-Path $install "zoop.exe"
$cli = Join-Path $install "cli\zoop.exe"
$arg = '"--user-data-dir=' + $root.FullName + '"'
function Invoke-ZoopCheck([string]$Command, [bool]$ShouldPass) {
    $stdout = Join-Path $root.FullName "stdout"
    $stderr = Join-Path $root.FullName "stderr"
    $client = Start-Process -FilePath $cli -ArgumentList "$arg $Command" -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $timeout = if ($Command -eq "local start") { 95000 } else { 30000 }
    if (!$client.WaitForExit($timeout)) {
        $client.Kill()
        throw "CLI timeout"
    }
    $client.WaitForExit()
    if (($client.ExitCode -eq 0) -ne $ShouldPass) { throw "Unexpected CLI exit for $Command" }
    if ($ShouldPass) { return Get-Content -Raw -LiteralPath $stdout | ConvertFrom-Json }
}
# Windows a person can see: visible, not a tool window, with a real size. Helper windows
# from the tray and single-instance code are 0x0 tool windows and do not count.
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class ZoopWindows {
    delegate bool Callback(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback f, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    public struct Rect { public int Left, Top, Right, Bottom; }
    public static int Shown(int pid) {
        int n = 0;
        EnumWindows((h, l) => {
            uint p; Rect r;
            GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h) && (GetWindowLong(h, -20) & 0x80) == 0
                && GetWindowRect(h, out r) && r.Right - r.Left > 1 && r.Bottom - r.Top > 1) n++;
            return true;
        }, IntPtr.Zero);
        return n;
    }
}
"@
$app = $null
$installed = $false
try {
    $setup = Start-Process -FilePath $Installer -ArgumentList "/S" -Wait -PassThru
    if ($setup.ExitCode -ne 0) { throw "Install failed" }
    $installed = $true
    foreach ($item in @($exe, $cli, $reg, $shortcut, "$install\WebView2Loader.dll", "$install\PairkitePoint.exe", "$install\agent-desktop-win32-x64.exe")) {
        if (!(Test-Path -LiteralPath $item)) { throw "Missing $item" }
    }
    $bytes = (Get-ChildItem -File -Recurse -LiteralPath $install | Measure-Object -Property Length -Sum).Sum
    $app = Start-Process -FilePath $exe -ArgumentList $arg -PassThru
    $endpoint = Join-Path $root.FullName "agent-endpoint.json"
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        if ($timer.Elapsed.TotalSeconds -gt 20 -or $app.HasExited) { throw "No agent endpoint" }
        Start-Sleep -Milliseconds 100
    } until (Test-Path -LiteralPath $endpoint)
    if ((Get-Content -LiteralPath $endpoint -Raw | ConvertFrom-Json).pid -ne $app.Id) { throw "Wrong endpoint" }
    do {
        $state = Invoke-ZoopCheck "session" $true
        if ($timer.Elapsed.TotalSeconds -gt 30 -or $state.connected) { throw "Unexpected session state" }
        Start-Sleep -Milliseconds 200
    } until ($state.uiReady -and $state.barReady)
    $bundled = & $exe "--user-data-dir=$($root.FullName)" --cli session | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or !$bundled.uiReady) { throw "Bundled legacy client failed" }
    $version = [regex]::Match((Get-Content -Raw "$PSScriptRoot/Cargo.toml"), '(?m)^version="([^"]+)"').Groups[1].Value
    if ((& $cli --version) -ne $version) { throw "Standalone client version mismatch" }
    Invoke-ZoopCheck "local windows" $false
    Invoke-ZoopCheck "history" $false
    Invoke-ZoopCheck "snapshot w-1 --visual-fallback" $false
    Invoke-ZoopCheck "local snapshot w-1 --visual-fallback" $false
    Invoke-ZoopCheck "batch focus w-1 press w-1 ctrl+l find w-1 Address" $false
    Invoke-ZoopCheck "record start" $false
    Invoke-ZoopCheck "local record start" $false
    Invoke-ZoopCheck "windows" $false
    $trials = @()
    if ($Attended) {
        . "$PSScriptRoot\qa-windows-workload.ps1"
        $trials = @(Measure-ZoopWorkload)
    }
    if (!$app.CloseMainWindow() -or !$app.WaitForExit(10000)) { throw "Quit failed" }
    if (Test-Path -LiteralPath $endpoint) { throw "Stale endpoint" }
    # An agent cold start runs hidden with a tray icon; opening Zoop again shows that window. This
    # is with the usual profile: one with a profile of its own is another Zoop.
    $endpoint = Join-Path $usual "agent-endpoint.json"
    $app = Start-Process -FilePath $exe -ArgumentList "--background" -PassThru
    $timer.Restart()
    do {
        if ($timer.Elapsed.TotalSeconds -gt 20 -or $app.HasExited) { throw "No background endpoint" }
        Start-Sleep -Milliseconds 100
    } until (Test-Path -LiteralPath $endpoint)
    Start-Sleep -Seconds 2
    if ([ZoopWindows]::Shown($app.Id) -ne 0) { throw "Background start showed a window" }
    $again = Start-Process -FilePath $exe -PassThru
    if (!$again.WaitForExit(15000)) { throw "Second launch kept running" }
    $timer.Restart()
    do {
        if ($timer.Elapsed.TotalSeconds -gt 10) { throw "Second launch did not show the running window" }
        Start-Sleep -Milliseconds 200
    } until ([ZoopWindows]::Shown($app.Id) -gt 0)
    $app.Refresh()
    if (!$app.CloseMainWindow()) { throw "Window close failed" }
    Start-Sleep -Seconds 2
    if ($app.HasExited) { throw "Closing the window quit a tray-backed app" }
    if ([ZoopWindows]::Shown($app.Id) -ne 0) { throw "Closing the window did not hide it" }
    $app.Kill(); $app.WaitForExit()
} finally {
    if ($app -and !$app.HasExited) { $app.Kill(); $app.WaitForExit() }
    if ($installed) {
        $remove = Start-Process -FilePath "$install\Uninstall.exe" -ArgumentList "/S" -PassThru -Wait
        if ($remove.ExitCode -ne 0) { throw "Uninstall failed" }
    }
    Remove-Item -LiteralPath $root.FullName -Recurse -Force
    # Made by this test: there was none before it.
    if (Test-Path -LiteralPath $usual) { Remove-Item -LiteralPath $usual -Recurse -Force -ErrorAction SilentlyContinue }
}
foreach ($item in @($install, $reg, $shortcut)) {
    if (Test-Path -LiteralPath $item) { throw "Uninstall left $item" }
}
[pscustomobject]@{InstalledFileBytes=$bytes; InstallerSHA256=$ExpectedSHA256; Uninstalled=$true; Workload=$trials} | ConvertTo-Json
