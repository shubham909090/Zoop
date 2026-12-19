#Requires -Version 7.2
<#
.SYNOPSIS
  Real install / launch / agent-entry / uninstall smoke test for the Pairkite NSIS installer (Windows x64).

.DESCRIPTION
  Runs only on an ephemeral GitHub-hosted Windows x64 runner, or on a deliberately disposable
  account that is named explicitly (see -DisposableAccount). It refuses before changing anything when
  Pairkite (or an earlier WindowHarbor) is already installed, its profile exists, its shortcuts exist, or it is running.

  Steps (each bounded by a timeout):
    1. Preflight: environment guard, artifact checks (name, PE header, optional sha256), clean state.
    2. Silent per-user install: "<installer> /S". Checks install dir, exe version, bundled engine + sha256
       sidecar, uninstall registry entry, shortcuts.
    3. Agent CLI with the app closed: "--cli session" fails with "not running".
    4. App launch: main window appears, the private agent endpoint file is written by the launched pid.
    5. CLI disconnected: "--cli session" reports connected=false, "--cli status" fails with "not connected".
    6. Private stdio MCP: initialize, tools/list (exactly the 12 tools), remote_session (connected=false),
       remote_status (isError, "not connected"); the server exits after stdin closes.
    7. Graceful close: the app exits, the endpoint file is removed, the CLI reports "not running" again.
    7b. Background start ("--background", as an agent cold start does): endpoint written, no visible window.
    8. Silent uninstall: "Uninstall Pairkite.exe /currentuser /S". Install dir, profile
       (deleteAppDataOnUninstall), registry entries and shortcuts are gone.
  On any failure, a scoped cleanup removes only what this run created (exact paths recorded at preflight).

  Never printed: the agent endpoint token, the endpoint pipe name, environment variables. Output excerpts
  are clipped and long hex strings are redacted.

  Exit codes: 0 PASS, 1 FAIL, 2 REFUSED/UNAVAILABLE (nothing was changed).

.EXAMPLE
  pwsh -NoProfile -File qa/packaged/windows-install.ps1 -Installer release/Pairkite-Setup-0.3.0-x64.exe
#>
[CmdletBinding()]
param(
  # The NSIS installer (Pairkite-Setup-<version>-x64.exe), or the folder that holds exactly one.
  [Parameter(Mandatory)][string]$Installer,
  # Optional: refuse unless the installer has exactly this sha256.
  [ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedSha256,
  # Outside GitHub-hosted runners: also set WINDOWHARBOR_QA_DISPOSABLE_ACCOUNT to this account's user name.
  [switch]$DisposableAccount,
  [ValidateRange(10, 600)][int]$InstallTimeoutSec = 180,
  [ValidateRange(10, 300)][int]$LaunchTimeoutSec = 90,
  [ValidateRange(5, 120)][int]$CommandTimeoutSec = 30,
  [ValidateRange(10, 600)][int]$UninstallTimeoutSec = 120
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Product = 'Pairkite'
# Kept from before the rename on purpose: the npm package name (windowharbor) still names the
# per-user install folder and the installer cache, and old WindowHarbor installs, profiles,
# shortcuts and processes must count as existing state too.
$PackageName = 'windowharbor'
$LegacyProduct = 'WindowHarbor'
$ExpectedTools = @('local_history', 'remote_admin', 'remote_batch', 'remote_click', 'remote_control', 'remote_flow', 'remote_launch', 'remote_press', 'remote_right_click', 'remote_scroll', 'remote_session', 'remote_set_value', 'remote_shell', 'remote_snapshot', 'remote_status', 'remote_surface', 'remote_terminal', 'remote_visual', 'remote_web', 'remote_window', 'remote_windows')
$UninstallRoots = @(
  'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
  'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
)

# ------------------------------------------------------------------ output

function Hide-Sensitive([string]$Text, [int]$Max = 400) {
  if ($null -eq $Text) { return '' }
  $t = $Text -replace '\\\\\.\\pipe\\[^\s"'']+', '<pipe>'
  $t = $t -replace '[0-9a-fA-F]{32,}', '<redacted>'
  $t = ($t -replace '\s+', ' ').Trim()
  if ($t.Length -gt $Max) { $t = $t.Substring(0, $Max) + '…' }
  return $t
}
function Log([string]$m) { Write-Host "[win-install] $m" }
function Pass([string]$m) { Write-Host "[win-install] PASS $m" }
function Fail([string]$m) { throw [System.Exception]::new($m) }
function Refuse([string]$m) { $e = [System.InvalidOperationException]::new($m); $e.Data['windowharbor-qa-refused'] = $true; throw $e }
function Annotate([string]$level, [string]$m) {
  if ($env:GITHUB_ACTIONS -eq 'true') {
    $e = $m.Replace('%', '%25').Replace("`r", '%0D').Replace("`n", '%0A')
    Write-Host "::$level title=Pairkite Windows install smoke::$e"
  }
}

# ------------------------------------------------------------------ helpers

# Runs a program with a hard time limit; kills its whole tree on timeout. Arguments are passed verbatim.
function Invoke-Bounded([string]$File, [string[]]$Arguments, [int]$TimeoutSec, [string]$Label) {
  $psi = [System.Diagnostics.ProcessStartInfo]::new($File)
  foreach ($a in $Arguments) { $psi.ArgumentList.Add($a) }
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.RedirectStandardInput = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $psi.StandardOutputEncoding = [System.Text.UTF8Encoding]::new($false)
  $psi.StandardErrorEncoding = [System.Text.UTF8Encoding]::new($false)
  $p = [System.Diagnostics.Process]::Start($psi)
  try {
    $p.StandardInput.Close()
    $out = $p.StandardOutput.ReadToEndAsync()
    $err = $p.StandardError.ReadToEndAsync()
    if (-not $p.WaitForExit($TimeoutSec * 1000)) {
      try { $p.Kill($true) } catch {}
      Fail "$Label did not finish within $TimeoutSec s and was killed. Raise the matching -*TimeoutSec only if the runner is known to be slow; otherwise the process is hanging."
    }
    $p.WaitForExit()
    [void]$out.Wait(5000); [void]$err.Wait(5000)
    return [pscustomobject]@{ Code = $p.ExitCode; Out = $(if ($out.IsCompleted) { $out.Result } else { '' }); Err = $(if ($err.IsCompleted) { $err.Result } else { '' }) }
  } finally { $p.Dispose() }
}

function Wait-Until([scriptblock]$Condition, [int]$TimeoutSec, [int]$PollMs = 500) {
  $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSec)
  while ([DateTime]::UtcNow -lt $deadline) {
    if (& $Condition) { return $true }
    Start-Sleep -Milliseconds $PollMs
  }
  return [bool](& $Condition)
}

function Get-ProductUninstallEntries {
  foreach ($root in $UninstallRoots) {
    if (-not (Test-Path -LiteralPath $root)) { continue }
    foreach ($key in Get-ChildItem -LiteralPath $root -ErrorAction SilentlyContinue) {
      $p = Get-ItemProperty -LiteralPath $key.PSPath -ErrorAction SilentlyContinue
      if ($p -and $p.PSObject.Properties['DisplayName'] -and "$($p.DisplayName)" -match "^($Product|$LegacyProduct)(\s|$)") {
        [pscustomobject]@{ Root = $root; Name = $key.PSChildName; Path = $key.PSPath; Props = $p }
      }
    }
  }
}

function Get-ProcessesUnder([string]$Dir) {
  $prefix = $Dir.TrimEnd('\') + '\'
  Get-Process -ErrorAction SilentlyContinue | Where-Object {
    try { $_.Path -and $_.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) } catch { $false }
  }
}

function Stop-ProcessesUnder([string]$Dir) {
  foreach ($p in @(Get-ProcessesUnder $Dir)) { try { $p.Kill($true) } catch {} }
  [void](Wait-Until { @(Get-ProcessesUnder $Dir).Count -eq 0 } 15)
}

function Test-Pe([string]$File) {
  $fs = [System.IO.File]::OpenRead($File)
  try { $b = [byte[]]::new(2); [void]$fs.Read($b, 0, 2); return ($b[0] -eq 0x4D -and $b[1] -eq 0x5A) } finally { $fs.Dispose() }
}

function ConvertFrom-JsonSafe([string]$Text) {
  try { return ($Text | ConvertFrom-Json -AsHashtable -Depth 20) } catch { return $null }
}

# ------------------------------------------------------------------ state

if (-not $IsWindows -or -not $env:LOCALAPPDATA -or -not $env:APPDATA) {
  Write-Host 'RESULT: REFUSED — This test runs only on Windows (needs LOCALAPPDATA and APPDATA). Nothing was changed.'
  exit 2
}

$Paths = [ordered]@{
  # oneClick per-user NSIS names the folder after the package name, not productName.
  InstallDir   = Join-Path $env:LOCALAPPDATA "Programs\$PackageName"
  ProfileDir   = Join-Path $env:APPDATA $Product
  # Pairkite keeps using an existing WindowHarbor profile (src/main/profile.ts); the uninstaller
  # removes it too ($APPDATA\windowharbor, case-insensitive).
  LegacyProfileDir = Join-Path $env:APPDATA $LegacyProduct
  StartMenuLnk = Join-Path ([Environment]::GetFolderPath('Programs')) "$Product.lnk"
  DesktopLnk   = Join-Path ([Environment]::GetFolderPath('Desktop')) "$Product.lnk"
  LegacyStartMenuLnk = Join-Path ([Environment]::GetFolderPath('Programs')) "$LegacyProduct.lnk"
  LegacyDesktopLnk   = Join-Path ([Environment]::GetFolderPath('Desktop')) "$LegacyProduct.lnk"
}
# electron-builder copies the installer here on install, and its uninstaller does not remove it.
$UpdaterCacheDir = Join-Path $env:LOCALAPPDATA "$PackageName-updater"
$MachinePaths = @(
  $(if ($env:ProgramFiles) { Join-Path $env:ProgramFiles $Product }),
  $(if (${env:ProgramFiles(x86)}) { Join-Path ${env:ProgramFiles(x86)} $Product }),
  $(if ($env:ProgramFiles) { Join-Path $env:ProgramFiles $LegacyProduct }),
  $(if (${env:ProgramFiles(x86)}) { Join-Path ${env:ProgramFiles(x86)} $LegacyProduct })
) | Where-Object { $_ }

$script:Changed = $false          # set right before the installer runs; cleared after a clean uninstall
$script:Installed = $false        # this run ran the installer
$script:UninstallKey = $null      # exact HKCU uninstall key created by this install
$script:AppKey = $null            # exact HKCU\Software\<guid> key created by this install
$script:LaunchedApp = $null
$script:WorkDir = $null
$AppExe = Join-Path $Paths.InstallDir "$Product.exe"
$UninstallerExe = Join-Path $Paths.InstallDir "Uninstall $Product.exe"
$EndpointFile = Join-Path $Paths.ProfileDir 'agent-endpoint.json'

# ------------------------------------------------------------------ steps

function Assert-Environment {
  if (-not $IsWindows) { Refuse 'This test runs only on Windows.' }
  $osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture
  $procArch = [System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture
  if ("$osArch" -ne 'X64' -or "$procArch" -ne 'X64') { Refuse "Needs Windows x64 (OS $osArch, PowerShell $procArch)." }

  $hosted = $env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted' -and $env:RUNNER_OS -eq 'Windows'
  if ($hosted) {
    Log "environment: GitHub-hosted runner ($env:RUNNER_OS/$env:RUNNER_ARCH, image $(Hide-Sensitive $env:ImageOS 40))"
    return
  }
  if (-not $DisposableAccount) {
    Refuse ('Not an ephemeral GitHub-hosted runner (GITHUB_ACTIONS=true and RUNNER_ENVIRONMENT=github-hosted). ' +
      'This test really installs and uninstalls Pairkite for the current user and deletes its profile. ' +
      'Run it on a hosted runner, or on a throwaway account with -DisposableAccount and WINDOWHARBOR_QA_DISPOSABLE_ACCOUNT set to that account name.')
  }
  if (-not $env:USERNAME -or $env:WINDOWHARBOR_QA_DISPOSABLE_ACCOUNT -cne $env:USERNAME) {
    Refuse '-DisposableAccount needs WINDOWHARBOR_QA_DISPOSABLE_ACCOUNT set to exactly the current user name, to confirm this account is disposable.'
  }
  Log "environment: disposable account confirmed by WINDOWHARBOR_QA_DISPOSABLE_ACCOUNT"
}

function Resolve-Artifact {
  $item = Get-Item -LiteralPath $Installer -ErrorAction SilentlyContinue
  if (-not $item) { Refuse "Installer not found: $Installer" }
  $pattern = "^$Product-Setup-(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)-x64\.exe$"
  if ($item.PSIsContainer) {
    $found = @(Get-ChildItem -LiteralPath $item.FullName -File | Where-Object { $_.Name -match $pattern })
    if ($found.Count -ne 1) { Refuse "Expected exactly one $Product-Setup-<version>-x64.exe directly in $($item.FullName), found $($found.Count). Pass the file itself." }
    $item = $found[0]
  }
  if ($item.Name -notmatch $pattern) { Refuse "Unexpected installer name '$($item.Name)'. Expected $Product-Setup-<version>-x64.exe (electron-builder nsis artifactName)." }
  $version = $Matches[1]
  if ($item.Length -lt 10MB) { Refuse "Installer $($item.Name) is only $([math]::Round($item.Length / 1MB, 1)) MiB; this is not a complete build." }
  if (-not (Test-Pe $item.FullName)) { Refuse "Installer $($item.Name) is not a Windows executable (no MZ header)." }
  $sha = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($ExpectedSha256 -and $sha -ne $ExpectedSha256.ToLowerInvariant()) { Refuse "Installer sha256 $sha does not match -ExpectedSha256. Wrong or modified artifact." }
  Log "artifact $($item.Name) ($([math]::Round($item.Length / 1MB, 1)) MiB) sha256 $sha"
  return [pscustomobject]@{ File = $item.FullName; Version = $version }
}

function Assert-CleanState {
  $problems = [System.Collections.Generic.List[string]]::new()
  foreach ($k in $Paths.Keys) { if (Test-Path -LiteralPath $Paths[$k]) { $problems.Add("$k exists: $($Paths[$k])") } }
  if (Test-Path -LiteralPath $UpdaterCacheDir) { $problems.Add("installer cache exists: $UpdaterCacheDir") }
  foreach ($m in $MachinePaths) { if (Test-Path -LiteralPath $m) { $problems.Add("machine-wide install exists: $m") } }
  foreach ($e in @(Get-ProductUninstallEntries)) { $problems.Add("uninstall entry exists: $($e.Root)\$($e.Name) ($($e.Props.DisplayName))") }
  $running = @(Get-Process -Name $Product, $LegacyProduct -ErrorAction SilentlyContinue)
  if ($running.Count) { $problems.Add("$Product or $LegacyProduct is running (pid $($running.Id -join ', '))") }
  if ($problems.Count) {
    Refuse ("An existing $Product install, profile or process would be affected. Nothing was changed. Use a fresh runner or disposable account. Found: " + ($problems -join '; '))
  }
  Pass 'clean state: no install, profile, shortcuts, uninstall entries or running process'
}

function Install-Artifact($Artifact) {
  $script:Changed = $true
  $script:Installed = $true
  Log "installing silently (per-user, /S), limit $InstallTimeoutSec s"
  $r = Invoke-Bounded $Artifact.File @('/S') $InstallTimeoutSec 'Installer'
  if ($r.Code -ne 0) { Fail "Installer exited with code $($r.Code). Check that the artifact is a per-user oneClick NSIS build and that %LOCALAPPDATA% is writable." }
  if (-not (Wait-Until { Test-Path -LiteralPath $AppExe } 30)) { Fail "Installer finished but $AppExe is missing. The install directory differs from the expected per-user path or the install failed silently." }

  $entries = @(Get-ProductUninstallEntries)
  $hkcu = @($entries | Where-Object { $_.Root -like 'HKCU:*' })
  if ($hkcu.Count -ne 1 -or $entries.Count -ne 1) { Fail "Expected exactly one HKCU uninstall entry for $Product after a per-user install, found $($hkcu.Count) HKCU / $($entries.Count) total." }
  $script:UninstallKey = $hkcu[0].Path
  $props = $hkcu[0].Props
  $guidKey = "HKCU:\Software\$($hkcu[0].Name)"
  if (Test-Path -LiteralPath $guidKey) { $script:AppKey = $guidKey }
  if ($props.PSObject.Properties['InstallLocation'] -and $props.InstallLocation) {
    $loc = [System.IO.Path]::GetFullPath("$($props.InstallLocation)").TrimEnd('\')
    if ($loc -ine $Paths.InstallDir.TrimEnd('\')) { Fail "Uninstall entry InstallLocation is $loc, expected $($Paths.InstallDir)." }
  }
  if (-not ($props.PSObject.Properties['UninstallString'] -and "$($props.UninstallString)".IndexOf($UninstallerExe, [StringComparison]::OrdinalIgnoreCase) -ge 0)) {
    Fail "Uninstall entry does not point at $UninstallerExe."
  }
  if (-not (Test-Path -LiteralPath $UninstallerExe)) { Fail "Uninstaller missing: $UninstallerExe" }

  $ver = (Get-Item -LiteralPath $AppExe).VersionInfo.ProductVersion
  if ("$ver" -notlike "$($Artifact.Version)*") { Fail "Installed $Product.exe reports version '$ver', installer is $($Artifact.Version). A stale or different build was installed." }

  $engine = Join-Path $Paths.InstallDir 'resources\agent-desktop\agent-desktop-win32-x64.exe'
  if (-not (Test-Path -LiteralPath $engine)) { Fail "Bundled engine missing: $engine (electron-builder win.extraResources)." }
  $sidecar = "$engine.sha256"
  if (-not (Test-Path -LiteralPath $sidecar)) { Fail "Engine sha256 sidecar missing: $sidecar (the app refuses to start sessions without it)." }
  $want = ((Get-Content -LiteralPath $sidecar -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
  $got = (Get-FileHash -LiteralPath $engine -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($want -ne $got) { Fail 'Installed engine does not match its sha256 sidecar.' }
  if (-not (Test-Path -LiteralPath (Join-Path $Paths.InstallDir 'resources\app.asar'))) { Fail 'resources\app.asar missing from the install.' }

  $missing = @($Paths.StartMenuLnk, $Paths.DesktopLnk | Where-Object { -not (Test-Path -LiteralPath $_) })
  if ($missing.Count) { Log "note: shortcut(s) not created: $($missing -join ', ')" }
  Pass "installed $($Artifact.Version) to $($Paths.InstallDir) (uninstall entry, engine sha256, app.asar ok)"
}

function Invoke-Cli([string[]]$CliArgs) {
  return Invoke-Bounded $AppExe (@('--cli') + $CliArgs) $CommandTimeoutSec "'$Product --cli $($CliArgs -join ' ')'"
}

function Assert-CliNotRunning([string]$When) {
  $r = Invoke-Cli @('session')
  if ($r.Code -eq 0) { Fail "--cli session succeeded $When, but no $Product window should be running. stdout: $(Hide-Sensitive $r.Out)" }
  if ($r.Err -notmatch 'not running') { Fail "--cli session $When exited $($r.Code) without the 'not running' guidance. stderr: $(Hide-Sensitive $r.Err)" }
  Pass "CLI $When reports '$Product is not running' (exit $($r.Code))"
}

function Start-App {
  $script:WorkDir = Join-Path ($(if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() })) ("windowharbor-qa-" + [guid]::NewGuid().ToString('N').Substring(0, 12))
  New-Item -ItemType Directory -Path $script:WorkDir | Out-Null
  Log "launching $AppExe, limit $LaunchTimeoutSec s"
  $script:LaunchedApp = Start-Process -FilePath $AppExe -WorkingDirectory $Paths.InstallDir -PassThru `
    -RedirectStandardOutput (Join-Path $script:WorkDir 'app.stdout.log') -RedirectStandardError (Join-Path $script:WorkDir 'app.stderr.log')
  $app = $script:LaunchedApp
  $ok = Wait-Until {
    if ($app.HasExited) { return $true }
    $app.Refresh()
    if ($app.MainWindowHandle -eq [IntPtr]::Zero) { return $false }
    $ep = if (Test-Path -LiteralPath $EndpointFile) { ConvertFrom-JsonSafe (Get-Content -LiteralPath $EndpointFile -Raw -ErrorAction SilentlyContinue) }
    return ($ep -is [hashtable] -and $ep['pid'] -eq $app.Id)
  } $LaunchTimeoutSec
  if ($app.HasExited) { Fail "$Product exited during startup with code $($app.ExitCode). stderr: $(Get-AppStderr)" }
  if (-not $ok) {
    $app.Refresh()
    $why = if ($app.MainWindowHandle -eq [IntPtr]::Zero) { 'no main window appeared' } elseif (-not (Test-Path -LiteralPath $EndpointFile)) { "the agent endpoint file $EndpointFile was not written (local agent channel failed to start)" } else { 'the agent endpoint file belongs to a different process' }
    Fail "$Product did not become ready within $LaunchTimeoutSec s: $why. stderr: $(Get-AppStderr)"
  }
  # Shape only; never print the token or pipe name.
  $ep = ConvertFrom-JsonSafe (Get-Content -LiteralPath $EndpointFile -Raw -ErrorAction SilentlyContinue)
  if (-not ($ep -is [hashtable])) { Fail "Agent endpoint file $EndpointFile disappeared or is unreadable while the app is running." }
  if (-not ($ep['path'] -is [string] -and $ep['path'].StartsWith('\\.\pipe\windowharbor-'))) { Fail 'Agent endpoint is not a private windowharbor named pipe.' }
  if (-not ($ep['token'] -is [string] -and $ep['token'] -match '^[0-9a-f]{64}$')) { Fail 'Agent endpoint token has an unexpected shape.' }
  Pass "app running (pid $($app.Id)): main window shown, private named-pipe endpoint written by this pid"
}

function Get-AppStderr {
  if (-not $script:WorkDir) { return '' }
  $f = Join-Path $script:WorkDir 'app.stderr.log'
  if (Test-Path -LiteralPath $f) { return Hide-Sensitive (Get-Content -LiteralPath $f -Raw -ErrorAction SilentlyContinue) 600 }
  return ''
}

function Assert-CliDisconnected {
  $r = Invoke-Cli @('session')
  if ($r.Code -ne 0) { Fail "--cli session exited $($r.Code) while the app is running; the CLI cannot reach the window over local IPC. stderr: $(Hide-Sensitive $r.Err)" }
  $j = ConvertFrom-JsonSafe $r.Out
  if (-not ($j -is [hashtable])) { Fail "--cli session printed no JSON. stdout: $(Hide-Sensitive $r.Out)" }
  if ($j['connected'] -ne $false) { Fail "--cli session reports connected=$($j['connected']) without any session." }
  if (-not $j['hint']) { Fail '--cli session (disconnected) has no hint for the agent.' }
  Pass '--cli session: connected=false with hint'

  $r = Invoke-Cli @('status')
  if ($r.Code -eq 0) { Fail "--cli status succeeded without a session. stdout: $(Hide-Sensitive $r.Out)" }
  if ($r.Err -notmatch 'not connected') { Fail "--cli status failed (exit $($r.Code)) but not with 'not connected'. stderr: $(Hide-Sensitive $r.Err)" }
  Pass "--cli status: refused with 'not connected' (exit $($r.Code))"
}

function Assert-Mcp([string]$Version) {
  $psi = [System.Diagnostics.ProcessStartInfo]::new($AppExe)
  $psi.ArgumentList.Add('--mcp')
  $psi.UseShellExecute = $false
  $psi.CreateNoWindow = $true
  $psi.RedirectStandardInput = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $utf8 = [System.Text.UTF8Encoding]::new($false)
  $psi.StandardInputEncoding = $utf8
  $psi.StandardOutputEncoding = $utf8
  $psi.StandardErrorEncoding = $utf8
  $p = [System.Diagnostics.Process]::Start($psi)
  $errTask = $p.StandardError.ReadToEndAsync()
  try {
    $calls = @(
      @{ jsonrpc = '2.0'; id = 1; method = 'initialize'; params = @{ protocolVersion = '2025-11-25'; capabilities = @{}; clientInfo = @{ name = 'windowharbor-win-install-qa'; version = '0' } } },
      @{ jsonrpc = '2.0'; method = 'notifications/initialized' },
      @{ jsonrpc = '2.0'; id = 2; method = 'tools/list'; params = @{} },
      @{ jsonrpc = '2.0'; id = 3; method = 'tools/call'; params = @{ name = 'remote_session'; arguments = @{} } },
      @{ jsonrpc = '2.0'; id = 4; method = 'tools/call'; params = @{ name = 'remote_status'; arguments = @{} } }
    )
    foreach ($c in $calls) { $p.StandardInput.Write(($c | ConvertTo-Json -Depth 10 -Compress) + "`n") }
    $p.StandardInput.Flush()

    $replies = @{}
    $deadline = [DateTime]::UtcNow.AddSeconds($CommandTimeoutSec)
    $read = $null
    while ($replies.Count -lt 4) {
      $left = [int]($deadline - [DateTime]::UtcNow).TotalMilliseconds
      if ($null -eq $read) { $read = $p.StandardOutput.ReadLineAsync() }
      if ($left -le 0 -or -not $read.Wait([Math]::Max($left, 1))) {
        $missing = @(1..4 | Where-Object { -not $replies.ContainsKey($_) }) -join ', '
        Fail "MCP server sent no reply for request id(s) $missing within $CommandTimeoutSec s. The --mcp entry may be blocked on the local IPC or not reading stdin."
      }
      $line = $read.Result; $read = $null
      if ($null -eq $line) { Fail "MCP server closed stdout before answering (Windows: the --mcp entry must read the inherited stdin pipe, not Electron's EOF process.stdin; see src/agent/stdin.ts) (exit $(if ($p.HasExited) { $p.ExitCode } else { '?' })). stderr: $(Hide-Sensitive ($(if ($errTask.Wait(2000)) { $errTask.Result } else { '' })))" }
      $msg = ConvertFrom-JsonSafe $line
      if (-not ($msg -is [hashtable])) { Log "note: ignored non-JSON stdout line: $(Hide-Sensitive $line 120)"; continue }
      if ($msg.ContainsKey('id') -and $null -ne $msg['id']) { $replies[[int]$msg['id']] = $msg }
    }
    foreach ($id in 1..4) {
      if ($replies[$id].ContainsKey('error') -or -not $replies[$id].ContainsKey('result')) { Fail "MCP request id $id returned a JSON-RPC error: $(Hide-Sensitive ($replies[$id] | ConvertTo-Json -Depth 6 -Compress))" }
    }

    $init = $replies[1]['result']
    if (-not ($init -is [hashtable] -and $init['serverInfo'] -is [hashtable])) { Fail "MCP initialize result has no serverInfo: $(Hide-Sensitive ($init | ConvertTo-Json -Depth 4 -Compress))" }
    if ($init['protocolVersion'] -ne '2025-11-25') { Fail "MCP initialize negotiated '$($init['protocolVersion'])', expected 2025-11-25." }
    if ($init['serverInfo']['name'] -ne 'zoop') { Fail "MCP serverInfo.name is '$($init['serverInfo']['name'])', expected zoop." }
    if ($init['serverInfo']['version'] -ne $Version) { Fail "MCP serverInfo.version is '$($init['serverInfo']['version'])', installer is $Version." }
    if (-not ($init['capabilities'] -is [hashtable] -and $init['capabilities'].ContainsKey('tools'))) { Fail 'MCP initialize does not advertise the tools capability.' }
    Pass "MCP initialize: zoop $Version, protocol 2025-11-25"

    $names = @($replies[2]['result']['tools'] | ForEach-Object { $_['name'] } | Sort-Object)
    if (($names -join ',') -ne (($ExpectedTools | Sort-Object) -join ',')) { Fail "MCP tools/list returned [$($names -join ', ')], expected exactly [$($ExpectedTools -join ', ')]." }
    Pass "MCP tools/list: exactly $($names.Count) tools"

    $sess = $replies[3]['result']
    if ($sess['isError'] -eq $true) { Fail "MCP remote_session returned isError: $(Hide-Sensitive $sess['content'][0]['text'])" }
    $sj = ConvertFrom-JsonSafe $sess['content'][0]['text']
    if (-not ($sj -is [hashtable]) -or $sj['connected'] -ne $false) { Fail "MCP remote_session should report connected=false. Got: $(Hide-Sensitive $sess['content'][0]['text'])" }
    Pass 'MCP remote_session: connected=false (reached the running window over private IPC)'

    $st = $replies[4]['result']
    if ($st['isError'] -ne $true -or "$($st['content'][0]['text'])" -notmatch 'not connected') { Fail "MCP remote_status should be an error saying 'not connected'. Got isError=$($st['isError']): $(Hide-Sensitive $st['content'][0]['text'])" }
    Pass "MCP remote_status: isError with 'not connected'"

    $p.StandardInput.Close()
    if (-not $p.WaitForExit($CommandTimeoutSec * 1000)) { Fail "MCP server did not exit within $CommandTimeoutSec s after stdin closed." }
    if ($p.ExitCode -ne 0) { Fail "MCP server exited with code $($p.ExitCode) after stdin closed. stderr: $(Hide-Sensitive ($(if ($errTask.Wait(2000)) { $errTask.Result } else { '' })))" }
    $kind = if ($errTask.Wait(2000) -and $errTask.Result -match 'stdin \((\w+)\) closed') { $Matches[1] } else { 'unknown' }
    Pass "MCP server exited 0 after stdin closed (stdin kind: $kind)"
  } finally {
    if (-not $p.HasExited) { try { $p.Kill($true) } catch {} }
    $p.Dispose()
  }
}

function Stop-App {
  $app = $script:LaunchedApp
  Log 'closing the main window'
  $app.Refresh()
  if (-not $app.HasExited) { [void]$app.CloseMainWindow() }
  if (-not (Wait-Until { $app.HasExited } $LaunchTimeoutSec)) { Fail "$Product did not exit within $LaunchTimeoutSec s after its window was closed (window-all-closed should quit)." }
  if (-not (Wait-Until { @(Get-ProcessesUnder $Paths.InstallDir).Count -eq 0 } 30)) {
    Fail "$Product child process(es) still running 30 s after the app exited: pid $(@(Get-ProcessesUnder $Paths.InstallDir).Id -join ', ')."
  }
  if (-not (Wait-Until { -not (Test-Path -LiteralPath $EndpointFile) } 10)) { Fail "Agent endpoint file was not removed when the app quit: $EndpointFile" }
  Pass "app exited cleanly (code $($app.ExitCode)); endpoint file removed"
}

# An agent cold start launches the app with --background: no window, only a tray icon.
function Test-BackgroundStart {
  Log "launching with --background, limit $LaunchTimeoutSec s"
  $p = Start-Process -FilePath $AppExe -ArgumentList '--background' -WorkingDirectory $Paths.InstallDir -PassThru
  $ok = Wait-Until {
    if ($p.HasExited) { return $true }
    $ep = if (Test-Path -LiteralPath $EndpointFile) { ConvertFrom-JsonSafe (Get-Content -LiteralPath $EndpointFile -Raw -ErrorAction SilentlyContinue) }
    return ($ep -is [hashtable] -and $ep['pid'] -eq $p.Id)
  } $LaunchTimeoutSec
  if ($p.HasExited) { Fail "$Product exited during a background start with code $($p.ExitCode)." }
  if (-not $ok) { Fail "$Product did not write the agent endpoint within $LaunchTimeoutSec s of a background start." }
  Start-Sleep -Seconds 3
  $p.Refresh()
  if ($p.MainWindowHandle -ne [IntPtr]::Zero) { Fail "A background start showed the $Product window." }
  Stop-ProcessesUnder $Paths.InstallDir
  if (-not (Wait-Until { @(Get-ProcessesUnder $Paths.InstallDir).Count -eq 0 } 30)) { Fail "$Product kept running after the background test stopped it." }
  Pass "background start: agent endpoint ready with no visible window"
}

function Uninstall-App {
  Log "uninstalling silently, limit $UninstallTimeoutSec s"
  # The NSIS uninstaller re-launches a temp copy of itself and returns early, so the result is polled.
  $r = Invoke-Bounded $UninstallerExe @('/currentuser', '/S') $UninstallTimeoutSec 'Uninstaller'
  if ($r.Code -ne 0) { Fail "Uninstaller exited with code $($r.Code). Is $Product still running?" }
  $done = Wait-Until {
    -not (Test-Path -LiteralPath $Paths.InstallDir) -and -not (Test-Path -LiteralPath $script:UninstallKey)
  } $UninstallTimeoutSec 1000
  $left = [System.Collections.Generic.List[string]]::new()
  if (-not $done) { $left.Add('uninstall did not complete in time') }
  foreach ($k in $Paths.Keys) { if (Test-Path -LiteralPath $Paths[$k]) { $left.Add("$k still exists: $($Paths[$k])") } }
  if ($script:UninstallKey -and (Test-Path -LiteralPath $script:UninstallKey)) { $left.Add('HKCU uninstall entry still exists') }
  if ($script:AppKey -and (Test-Path -LiteralPath $script:AppKey)) { $left.Add("$($script:AppKey) still exists") }
  if (@(Get-ProductUninstallEntries).Count) { $left.Add("a $Product uninstall entry still exists") }
  if (@(Get-Process -Name $Product -ErrorAction SilentlyContinue).Count) { $left.Add("$Product process still running") }
  if ($left.Count) { Fail ('Uninstall left state behind (nsis deleteAppDataOnUninstall should remove the profile): ' + ($left -join '; ')) }
  Pass 'uninstalled: install dir, profile, registry entries and shortcuts removed'
  if (Test-Path -LiteralPath $UpdaterCacheDir) {
    $w = "Uninstall leaves electron-builder's installer cache $UpdaterCacheDir behind (known electron-builder behavior; this run removes it)."
    Log "WARN $w"
    Annotate 'warning' $w
  }
  $script:Changed = $false
}

# Failure path only: removes exactly what this run created. Every path here was verified absent at preflight.
function Invoke-ScopedCleanup {
  Log 'cleanup: removing only what this run created'
  try { Stop-ProcessesUnder $Paths.InstallDir } catch { Log "cleanup: stop processes: $(Hide-Sensitive $_.Exception.Message)" }
  if (Test-Path -LiteralPath $UninstallerExe) {
    try { [void](Invoke-Bounded $UninstallerExe @('/currentuser', '/S') $UninstallTimeoutSec 'Cleanup uninstaller'); [void](Wait-Until { -not (Test-Path -LiteralPath $Paths.InstallDir) } $UninstallTimeoutSec 1000) }
    catch { Log "cleanup: uninstaller: $(Hide-Sensitive $_.Exception.Message)" }
  }
  foreach ($k in $Paths.Keys) {
    $p = $Paths[$k]
    if (Test-Path -LiteralPath $p) {
      try { Remove-Item -LiteralPath $p -Recurse -Force; Log "cleanup: removed $p" } catch { Log "cleanup: could not remove ${p}: $(Hide-Sensitive $_.Exception.Message)" }
    }
  }
  foreach ($key in @($script:UninstallKey, $script:AppKey)) {
    if ($key -and (Test-Path -LiteralPath $key)) {
      try { Remove-Item -LiteralPath $key -Recurse -Force; Log "cleanup: removed registry key $(Split-Path $key -Leaf)" } catch { Log "cleanup: could not remove registry key: $(Hide-Sensitive $_.Exception.Message)" }
    }
  }
}

# ------------------------------------------------------------------ main

$exitCode = 1
$result = $null
try {
  Assert-Environment
  $artifact = Resolve-Artifact
  Assert-CleanState
  Install-Artifact $artifact
  Assert-CliNotRunning 'before launch'
  Start-App
  Assert-CliDisconnected
  Assert-Mcp $artifact.Version
  Stop-App
  Assert-CliNotRunning 'after quit'
  Test-BackgroundStart
  Uninstall-App
  $exitCode = 0
  $result = 'RESULT: PASS'
} catch {
  $ex = $_.Exception
  while ($ex -is [System.Management.Automation.MethodInvocationException] -and $ex.InnerException) { $ex = $ex.InnerException }
  $msg = Hide-Sensitive $ex.Message 1200
  Annotate 'error' $msg
  if ($ex.Data['windowharbor-qa-refused'] -eq $true) {
    $exitCode = 2
    $result = "RESULT: REFUSED — $msg"
  } else {
    $exitCode = 1
    $result = "RESULT: FAIL — $msg"
    if ($ex.GetType() -ne [System.Exception] -and $_.ScriptStackTrace) {
      Log "at: $(Hide-Sensitive ($_.ScriptStackTrace -split "`n")[0] 200)"
    }
    $stderr = Get-AppStderr
    if ($stderr) { Log "app stderr (redacted): $stderr" }
  }
} finally {
  if ($script:Changed) { Invoke-ScopedCleanup }
  # Verified absent at preflight, so this run created it.
  if ($script:Installed -and (Test-Path -LiteralPath $UpdaterCacheDir)) {
    try { Remove-Item -LiteralPath $UpdaterCacheDir -Recurse -Force; Log "cleanup: removed $UpdaterCacheDir" } catch { Log "cleanup: could not remove ${UpdaterCacheDir}: $(Hide-Sensitive $_.Exception.Message)" }
  }
  if ($script:WorkDir -and (Test-Path -LiteralPath $script:WorkDir)) { Remove-Item -LiteralPath $script:WorkDir -Recurse -Force -ErrorAction SilentlyContinue }
}
Write-Host $result
exit $exitCode
