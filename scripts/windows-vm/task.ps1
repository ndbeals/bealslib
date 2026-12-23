# Runs <name>.ps1, in the folder below, on the signed-in user's desktop, which SSH's own session doesn't have. Its
# output goes to <name>.log; <name>.rc appears when it has ended, with its exit code.
param([string]$name, [switch]$elevated)
$run = "C:\t\run\$name" # path-ok
Remove-Item "$run.rc", "$run.log" -ErrorAction Ignore
$command = "& '$run.ps1' *> '$run.log'; Set-Content '$run.rc' `$LASTEXITCODE"
$action = New-ScheduledTaskAction -Execute powershell.exe -Argument "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -Command `"$command`""
$level = if ($elevated) { 'Highest' } else { 'Limited' }
$user = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel $level
Register-ScheduledTask "vm-$name" -Action $action -Principal $user -Force | Out-Null
Start-ScheduledTask "vm-$name"
