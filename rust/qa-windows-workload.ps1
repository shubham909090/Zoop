# Dot-sourced by qa-windows.ps1 only inside a clean, attended VM.
function Measure-ZoopWorkload {
    if (!$DisposableVM -or !$Attended) { throw "Requires both VM and attended flags" }
    $env:ZOOP_JSON = "1"  # raw control objects for the checks below
    $fixtures = @()
    $tag = "Zoop" + [guid]::NewGuid().ToString("N").Substring(0,10)
    $trials = @()
    $edge = Join-Path ${env:ProgramFiles(x86)} "Microsoft\Edge\Application\msedge.exe"
    if (!(Test-Path -LiteralPath $edge)) { throw "Use a clean VM with desktop Edge" }
    try {
        # Two separate browser profiles. Never attach to an existing browser.
        foreach ($i in 1,2) {
            $html = Join-Path $root.FullName "$i.html"
            $profileDir = Join-Path $root.FullName "edge$i"
            $content = "<title>$tag-$i</title><label>Address<input></label><button onclick='this.textContent=++window.count===1?&quot;ReadyOnce&quot;:&quot;Repeated&quot;'>CountOnce</button><script>window.count=0</script>"
            Set-Content -LiteralPath $html -Value $content -Encoding UTF8
            $url = ([uri]$html).AbsoluteUri
            $fixtures += Start-Process -FilePath $edge -ArgumentList "--user-data-dir=`"$profileDir`" --no-first-run --disable-background-networking --new-window `"$url`"" -PassThru
        }
        $forms = @"
Add-Type -AssemblyName System.Windows.Forms
`$form = New-Object System.Windows.Forms.Form
`$form.Text = '$tag-3'
`$field = New-Object System.Windows.Forms.TextBox
`$field.AccessibleName = 'FixtureField'
`$field.Text = 'FixtureReady'
`$form.Controls.Add(`$field)
[void]`$form.ShowDialog()
"@
        $fixtures += Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList "-NoProfile -STA -EncodedCommand $([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($forms)))" -PassThru
        [void](Read-Host "Wait for two Edge pages and a native form. Press Enter, then approve local view and control in Lab")
        $session = Invoke-ZoopCheck "local start" $true
        if (!$session.grants.interact) { throw "No control grant" }
        $list = Invoke-ZoopCheck "local windows" $true
        $ids = @()
        foreach ($i in 1,2,3) {
            $found = @($list.windows | Where-Object { $_.title -like "$tag-$i*" -and $_.pid -eq $fixtures[$i-1].Id })
            if ($found.Count -ne 1 -or $found[0].windowId -notmatch '^[a-zA-Z0-9_.:-]+$') { throw "No unique fixture $i with original PID" }
            $ids += $found[0].windowId
        }
        foreach ($trial in 1..6) {
            $watch = [Diagnostics.Stopwatch]::StartNew()
            $result = Invoke-ZoopCheck "local snapshot $($ids -join ' ')" $true
            $read = $watch.Elapsed.TotalMilliseconds
            if ($result.snapshots.Count -ne 3 -or @($result.snapshots | Where-Object { !$_.ok -or !$_.controls.Count }).Count) { throw "Missing window content" }
            $win = $ids[$trial % 2]
            $watch.Restart()
            $batch = Invoke-ZoopCheck "local batch focus $win press $win ctrl+l find $win Address" $true
            $ms = $watch.Elapsed.TotalMilliseconds
            if ($batch.results.Count -ne 3 -or !$batch.results[2].controls.Count) { throw "Browser focus or find failed" }
            $trials += [pscustomobject]@{Trial=$trial; ThreeWindowMs=$read; BatchMs=$ms; HostMs=$batch.hostMs}
        }
        $win = $ids[0]
        $snapshot = Invoke-ZoopCheck "local snapshot $win --query CountOnce" $true
        $button = @($snapshot.controls | Where-Object { $_.name -eq "CountOnce" -and $_.ref })
        if ($button.Count -ne 1 -or $button[0].ref -notmatch '^@[a-zA-Z0-9_-]+:[a-zA-Z0-9_-]+$') { throw "Missing or ambiguous counted target" }
        $ref = $button[0].ref
        $result = Invoke-ZoopCheck "local batch click $ref wait-for $win ReadyOnce" $true
        if (!$result.observed) { throw "Unconfirmed counted click. Do not retry." }
        Invoke-ZoopCheck "local click $ref" $false
        $check = Invoke-ZoopCheck "local snapshot $win --query ReadyOnce" $true
        if (!$check.controls.Count) { throw "Count changed after stale reference" }
        Write-Host "Select Take control on the bar. The check will continue automatically."
        $watch.Restart()
        do {
            Start-Sleep -Milliseconds 350
            $state = Invoke-ZoopCheck "local session" $true
            if (!$state.connected -or $watch.Elapsed.TotalSeconds -gt 60) { throw "No handoff" }
        } until ($state.stage -eq "owner-control")
        Invoke-ZoopCheck "local windows" $false
        Invoke-ZoopCheck "local snapshot $win --visual-fallback" $false
        Write-Host "Select Give back on the bar. Leave the keyboard and pointer idle."
        $watch.Restart()
        do {
            Start-Sleep -Milliseconds 350
            $state = Invoke-ZoopCheck "local session" $true
            if (!$state.connected -or $watch.Elapsed.TotalSeconds -gt 60) { throw "No handback" }
        } until ($state.stage -eq "ready" -and $state.grants.interact)
        Invoke-ZoopCheck "local click $ref" $false
        $null = Invoke-ZoopCheck "local snapshot $win" $true
        $null = Invoke-ZoopCheck "local stop" $true
        Invoke-ZoopCheck "local windows" $false
        return $trials
    } finally {
        foreach ($process in $fixtures) {
            if (!$process.HasExited) {
                [void]$process.CloseMainWindow()
                if (!$process.WaitForExit(5000)) { $process.Kill(); $process.WaitForExit() }
            }
        }
    }
}
