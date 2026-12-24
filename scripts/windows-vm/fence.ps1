# In a fresh clone, before anything else runs in it: keeps it off the owner's network, and lets it live for some hours.
# Fails if the Proxmox host can still be reached. Says "windows only" if Proxmox's own firewall didn't stop it.
param([string]$address, [int]$port, [int]$hours, [string]$private)
$ErrorActionPreference = 'Stop'

function Test-Reach {
    $client = New-Object Net.Sockets.TcpClient
    try { $client.ConnectAsync($address, $port).Wait(2000) } catch { $false } finally { $client.Dispose() }
}

$off = New-ScheduledTaskAction -Execute shutdown.exe -Argument '/s /f /t 0'
$at = New-ScheduledTaskTrigger -Once -At (Get-Date).AddHours($hours)
Register-ScheduledTask vm-limit -Action $off -Trigger $at -User SYSTEM -RunLevel Highest -Force | Out-Null

if (Test-Reach) { 'windows only' }
# The template may have it off. Whoever comes in stays allowed: that is SSH.
Set-NetFirewallProfile -All -Enabled True -DefaultInboundAction Allow -DefaultOutboundAction Allow
New-NetFirewallRule -DisplayName vm-fence -Direction Outbound -Action Block -RemoteAddress $private.Split(',') | Out-Null
if (Test-Reach) { throw "the clone still reaches ${address}:$port" }
