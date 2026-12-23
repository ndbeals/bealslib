# What the checks do on the desktop: dot-source it, then call one of the functions at the end.
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] struct FlashInfo { public uint size; public IntPtr window; public uint flags, count, rate; }
  [DllImport("user32.dll")] static extern bool FlashWindowEx(ref FlashInfo info);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, IntPtr extra);
  public static void Flash(IntPtr window) {
    var info = new FlashInfo { window = window, flags = 3, count = 3 };
    info.size = (uint)Marshal.SizeOf(info);
    FlashWindowEx(ref info);
  }
  // Windows lets only the program that got the last input change the front window. 0xE8 is no real key; Alt would
  // open the window's menu, and that blocks its thread.
  public static void Front(IntPtr window) { Keys(0xE8); SetForegroundWindow(window); }
  public static void Keys(params byte[] keys) {
    foreach (var key in keys) keybd_event(key, 0, Extended(key), IntPtr.Zero);
    Array.Reverse(keys);
    foreach (var key in keys) keybd_event(key, 0, Extended(key) | 2, IntPtr.Zero);
  }
  static uint Extended(byte key) { return key == 0x25 ? 1u : 0u; } // the left arrow
}
'@

function Say($text) { "$([DateTimeOffset]::Now.ToUnixTimeMilliseconds()) $text" }

# The test windows are this thread's, so it has to keep handling their messages.
function Pump($ms) {
    $end = (Get-Date).AddMilliseconds($ms)
    while ((Get-Date) -lt $end) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 20 }
}

function Window($title) {
    $form = New-Object Windows.Forms.Form
    $form.Text = $title
    $form.Show()
    $form
}

function Probe($log, $seconds) {
    Start-Process C:\t\probe.exe -ArgumentList 'watch', $log, $seconds -WindowStyle Hidden -PassThru # path-ok
}

# Focus and flashes, before and after each of two restarts of Explorer.
function Test-Explorer($log) {
    $a = Window 'T-A'; $b = Window 'T-B'; Pump 1000
    Say "windows $($a.Handle) $($b.Handle) $PID"
    $probe = Probe $log 90; Pump 2000
    foreach ($round in 0..2) {
        if ($round) {
            Say "restart $round"
            Stop-Process -Name explorer -Force
            Pump 12000
            if (!(Get-Process explorer -ErrorAction Ignore)) { Say 'explorer is gone'; exit 1 }
        }
        Say "round $round"
        [Win]::Front($a.Handle); Pump 700
        [Win]::Front($b.Handle); Pump 700
        [Win]::Flash($a.Handle); Pump 9000 # Windows can tell of a flash seconds later.
        Say 'done'
    }
    $probe.Kill()
}

# Leaves the window's virtual desktop and comes back.
function Test-Desktops($log) {
    $a = Window 'T-A'; Pump 1000
    $probe = Probe $log 14; Pump 2500
    [Win]::Keys(0x5B, 0x11, 0x44); Pump 4000 # Win+Ctrl+D: a new one
    [Win]::Keys(0x5B, 0x11, 0x25); Pump 3000 # Win+Ctrl+Left
    $probe.WaitForExit()
}
