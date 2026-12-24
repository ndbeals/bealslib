# Runs <name>.ps1, in the folder below, on the signed-in user's desktop, which SSH's own session doesn't have. Its
# output goes to <name>.log and its exit code to <name>.rc. Waits up to <seconds> for that, then says "ended <code>" and
# gives the output.
param([string]$name, [int]$seconds, [switch]$elevated)
$run = "C:\t\run\$name" # path-ok
Remove-Item "$run.rc", "$run.log" -ErrorAction Ignore
# The catch is for a script that PowerShell can't read.
$command = "try { & '$run.ps1' *> '$run.log'; `$code = [int]`$LASTEXITCODE } catch { `$_ | Out-File '$run.log' -Append; `$code = 1 }; Set-Content '$run.rc' `$code"
# Headless, as a console window would take the focus from the app.
$action = New-ScheduledTaskAction -Execute conhost.exe -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -Command `"$command`""
$level = if ($elevated) { 'Highest' } else { 'Limited' }
$user = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel $level
Register-ScheduledTask "vm-$name" -Action $action -Principal $user -Force | Out-Null
Start-ScheduledTask "vm-$name"
$end = (Get-Date).AddSeconds($seconds)
while ((Get-Date) -lt $end) {
    if ((Test-Path "$run.rc") -and ($code = Get-Content "$run.rc")) {
        [Console]::OutputEncoding = [Text.Encoding]::UTF8
        "ended $code"
        Get-Content "$run.log"
        exit
    }
    Start-Sleep -Milliseconds 100
}
# One that took too long ends here, or the next one of this name would get its output.
if ($seconds) {
    Get-CimInstance Win32_Process -Filter "Name = 'powershell.exe'" | Where-Object CommandLine -like "*'$run.ps1'*" |
        ForEach-Object { Stop-Process $_.ProcessId -Force }
}
