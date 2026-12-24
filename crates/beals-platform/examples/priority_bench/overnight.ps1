# Runs the parts of priority_bench that only a person may start: the keyboard hook test, and the elevated and
# REALTIME runs. Agents never run this. It asks a few questions first; then it needs nobody for about 80 minutes.
#
#   powershell -ExecutionPolicy Bypass -File crates/beals-platform/examples/priority_bench/overnight.ps1
#
# -SkipElevated leaves out the runs that need an administrator. The other parameter is for the script itself.
param([switch]$SkipElevated, [string]$ElevatedFor)

$root = (Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
Set-Location $root

function Step($log, $title, $bench, $arguments) {
    "" | Tee-Object -FilePath $log -Append
    "== $(Get-Date -Format 'HH:mm:ss') $title" | Tee-Object -FilePath $log -Append
    & $bench @arguments 2>&1 | ForEach-Object { "$_" } | Tee-Object -FilePath $log -Append
    "-- exit code $LASTEXITCODE" | Tee-Object -FilePath $log -Append
}

# The administrator's half: waits for the other half to finish, so that the two never overlap.
if ($ElevatedFor) {
    $log = Join-Path $ElevatedFor 'elevated.log'
    "waiting for the hook test" | Out-File $log
    $limit = (Get-Date).AddHours(4)
    while (-not (Test-Path (Join-Path $ElevatedFor 'go-elevated'))) {
        if ((Get-Date) -gt $limit) { "gave up waiting" | Out-File $log -Append; exit 1 }
        Start-Sleep 5
    }
    $bench = Join-Path $ElevatedFor 'priority_bench.exe'
    Step $log 'realtime, as administrator' $bench @('realtime')
    Step $log 'elevated plan' $bench @('plan', 'elevated')
    New-Item (Join-Path $ElevatedFor 'elevated-done') | Out-Null
    exit
}

$me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host 'Start this from a normal PowerShell, not as administrator: it asks for that itself.'
    exit 1
}

Write-Host 'Building the benchmark...'
mise exec -- cargo build --release -p beals-platform --features priority --example priority_bench
if ($LASTEXITCODE -ne 0) { Write-Host 'The build failed.'; exit 1 }
$out = Join-Path $root "target/priority-bench/overnight-$(Get-Date -Format 'yyyyMMdd-HHmmss')"
New-Item -ItemType Directory $out | Out-Null
# A copy, so that a build during the night can't replace it.
$bench = Join-Path $out 'priority_bench.exe'
Copy-Item 'target/release/examples/priority_bench.exe' $bench
$log = Join-Path $out 'overnight.log'

# Apps that may have a keyboard hook, which would add to the times, and builds, which load the CPU.
$names = '^(alt-tab|tavo.*|pcpanel.*|PowerToys.*|Discord.*|ShareX|iCUE|steam|steamwebhelper|NVIDIA Overlay|MSIAfterburner|RTSS|AutoHotkey.*|cargo|rustc)$'
while ($true) {
    $open = @(Get-Process | Where-Object { $_.ProcessName -match $names } | Select-Object -ExpandProperty ProcessName | Sort-Object -Unique)
    if ($open.Count -eq 0) { break }
    Write-Host ''
    Write-Host "Please quit these first: $($open -join ', ')"
    $answer = Read-Host 'Press Enter to check again, or type "go" to run with them open'
    if ($answer -eq 'go') { break }
}
"left open: $($open -join ', ')" | Out-File $log

if (-not $SkipElevated) {
    Write-Host 'Windows now asks for administrator rights, for the last part. Say no to leave that part out.'
    $shell = (Get-Process -Id $PID).Path
    $arguments = "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -ElevatedFor `"$out`""
    try { Start-Process $shell $arguments -Verb RunAs -WindowStyle Minimized -ErrorAction Stop }
    catch { $SkipElevated = $true; "no administrator rights: $_" | Tee-Object -FilePath $log -Append }
}

Write-Host ''
Write-Host 'Ready. It sends the release of an unassigned key and hooks the keyboard, but records no other keys.'
Write-Host 'Leave this window in front, and do not type, lock the PC or sign out. Switching the screen off is fine.'
Read-Host 'Press Enter to start'

try {
    $env:BEALS_LIVE_INPUT = '1'
    Step $log 'hook, a trial' $bench @('plan', 'input', '1', '1')
    # Renamed, so that it isn't taken for a result.
    Get-ChildItem 'target/priority-bench' -Directory -Filter '*-input' |
        Where-Object { $_.CreationTime -gt (Get-Item $out).CreationTime } |
        Rename-Item -NewName { "$($_.Name)-trial" }
    Step $log 'hook, 10 rounds' $bench @('plan', 'input', '10')
}
finally {
    $env:BEALS_LIVE_INPUT = $null
}
Step $log 'realtime, not as administrator' $bench @('realtime')
Step $log 'baseline plan' $bench @('plan', 'baseline')
if (-not $SkipElevated) {
    New-Item (Join-Path $out 'go-elevated') | Out-Null
    $limit = (Get-Date).AddHours(1)
    while (-not (Test-Path (Join-Path $out 'elevated-done')) -and (Get-Date) -lt $limit) { Start-Sleep 5 }
    if (Test-Path (Join-Path $out 'elevated-done')) { 'the elevated part is done' | Tee-Object -FilePath $log -Append }
    else { 'the elevated part did not finish' | Tee-Object -FilePath $log -Append }
}
"== $(Get-Date -Format 'HH:mm:ss') all done" | Tee-Object -FilePath $log -Append
Write-Host "The logs are in $out. Give the handoff document to a new Claude session."
