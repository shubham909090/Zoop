# Installs an older Lab build, starts it hidden the way an agent does, and waits for it
# to download, verify and switch to the published zoop-lab feed version on its own.
# For a disposable Windows x64 user, after qa-windows.ps1 has uninstalled its copy.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$ExpectedVersion,
    [switch]$DisposableVM
)
$ErrorActionPreference = "Stop"
if (!$DisposableVM -or ![Environment]::Is64BitProcess) { throw "Use 64-bit PowerShell in a disposable VM" }
# Builds before 0.7.0 install as "Zoop Lab", later ones as "Zoop".
$folders = @("Programs\Zoop", "Programs\Zoop Lab") | ForEach-Object { Join-Path $env:LOCALAPPDATA $_ }
if ($folders | Where-Object { Test-Path -LiteralPath $_ }) { throw "Existing Zoop installation. Use a clean snapshot." }
$install = $folders[0]
$root = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))
$exe = Join-Path $install "zoop.exe"
$cli = Join-Path $install "cli\zoop.exe"
$arg = '"--user-data-dir=' + $root.FullName + '"'
function Get-AppVersion {
    $stdout = Join-Path $root.FullName "stdout"
    $client = Start-Process -FilePath $cli -ArgumentList "$arg session" -PassThru -NoNewWindow -RedirectStandardOutput $stdout -RedirectStandardError (Join-Path $root.FullName "stderr")
    if (!$client.WaitForExit(20000)) { $client.Kill(); return $null }
    if ($client.ExitCode -ne 0) { return $null }
    try { return (Get-Content -Raw -LiteralPath $stdout | ConvertFrom-Json).appVersion } catch { return $null }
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
$installed = $false
try {
    $setup = Start-Process -FilePath $Installer -ArgumentList "/S" -Wait -PassThru
    if ($setup.ExitCode -ne 0) { throw "Install failed" }
    $installed = $true
    $install = $folders | Where-Object { Test-Path -LiteralPath (Join-Path $_ "zoop.exe") } | Select-Object -First 1
    if (!$install) { throw "Installer left no zoop.exe" }
    $exe = Join-Path $install "zoop.exe"
    $cli = Join-Path $install "cli\zoop.exe"
    $old = & $cli --version
    if ($old -eq $ExpectedVersion) { throw "The older installer is already $ExpectedVersion" }
    Start-Process -FilePath $exe -ArgumentList "$arg --background" | Out-Null
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $seen = @()
    do {
        if ($timer.Elapsed.TotalSeconds -gt 300) { throw "No update after 5 minutes. Versions seen: $($seen -join ', ')" }
        Start-Sleep -Seconds 5
        $now = Get-AppVersion
        if ($now -and $seen -notcontains $now) { $seen += $now; Write-Host "Running $now after $([int]$timer.Elapsed.TotalSeconds)s" }
    } until ($now -eq $ExpectedVersion)
    $endpoint = Get-Content -Raw -LiteralPath (Join-Path $root.FullName "agent-endpoint.json") | ConvertFrom-Json
    $running = (Get-Process -Id $endpoint.pid).Path
    $tree = Join-Path $root.FullName "Updates\$ExpectedVersion"
    if (!$running.StartsWith($tree, [StringComparison]::OrdinalIgnoreCase)) { throw "Updated app runs from $running" }
    if ([ZoopWindows]::Shown($endpoint.pid) -ne 0) { throw "The update showed a window" }
    Write-Host "PASS $old updated itself to $ExpectedVersion in the background in $([int]$timer.Elapsed.TotalSeconds)s"
} finally {
    Get-Process | Where-Object { $_.Path -and ($_.Path.StartsWith($install, [StringComparison]::OrdinalIgnoreCase) -or $_.Path.StartsWith($root.FullName, [StringComparison]::OrdinalIgnoreCase)) } |
        Stop-Process -Force -ErrorAction SilentlyContinue
    if ($installed) { Start-Process -FilePath (Join-Path $install "Uninstall.exe") -ArgumentList "/S" -Wait -ErrorAction SilentlyContinue | Out-Null }
}
