# The words for acting on the desktop. `vm do` has all of them; a check dot-sources this file. A place is a point in the
# picture, from the top left.
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] struct FlashInfo { public uint size; public IntPtr window; public uint flags, count, rate; }
  [DllImport("user32.dll")] static extern bool FlashWindowEx(ref FlashInfo info);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, IntPtr extra);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int x, int y, int data, IntPtr extra);
  public static void Flash(IntPtr window) {
    var info = new FlashInfo { window = window, flags = 3, count = 3 };
    info.size = (uint)Marshal.SizeOf(info);
    FlashWindowEx(ref info);
  }
  // Windows lets only the program that got the last input change the front window. 0xE8 is no real key; Alt would
  // open the window's menu, and that blocks its thread.
  public static void Front(IntPtr window) { Keys(0xE8); SetForegroundWindow(window); }
  public static void Keys(params byte[] keys) {
    foreach (var key in keys) keybd_event(key, 0, 0, IntPtr.Zero);
    Array.Reverse(keys);
    foreach (var key in keys) keybd_event(key, 0, 2, IntPtr.Zero);
  }
}
'@

function Say($text) { "$([DateTimeOffset]::Now.ToUnixTimeMilliseconds()) $text" }

# The test windows are this thread's, so it has to keep handling their messages.
function Pump($ms) {
    $end = (Get-Date).AddMilliseconds($ms)
    while ((Get-Date) -lt $end) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 20 }
}

# Every text the app in front tells of, with the middle of it. An app that draws itself (GPUI) may tell of none.
function See {
    $front = [Windows.Automation.AutomationElement]::FromHandle([Win]::GetForegroundWindow())
    foreach ($item in $front.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)) {
        $now = $item.Current
        if (!$now.Name -or $now.IsOffscreen -or $now.BoundingRectangle.IsEmpty) { continue }
        $box = $now.BoundingRectangle
        "($([int]($box.X + $box.Width / 2)), $([int]($box.Y + $box.Height / 2))) $($now.ControlType.ProgrammaticName -replace '.*\.') $($now.Name)"
    }
}

function Click($x, $y, $times = 1, [switch]$right) {
    [Windows.Forms.Cursor]::Position = New-Object Drawing.Point $x, $y
    Pump 50
    foreach ($i in 1..$times) {
        foreach ($flag in $(if ($right) { 8, 16 } else { 2, 4 })) { [Win]::mouse_event($flag, 0, 0, 0, [IntPtr]::Zero); Pump 30 }
    }
    Pump 300
}

# Down, or up if less than 0, over the place where the mouse is.
function Scroll($notches) { [Win]::mouse_event(0x800, 0, 0, -120 * $notches, [IntPtr]::Zero); Pump 300 }

function TypeText($text) { [Windows.Forms.SendKeys]::SendWait(($text -replace '[+^%~(){}\[\]]', '{$0}')); Pump 300 }

# As SendKeys writes them: ^s is Ctrl+S, + is Shift, % is Alt, {ENTER}, {TAB}, {ESC}, {F5}.
function Key($keys) { [Windows.Forms.SendKeys]::SendWait($keys); Pump 300 }

# Brings the window with this in its title to the front.
function Front($title) {
    $app = Get-Process | Where-Object { $_.MainWindowTitle -like "*$title*" } | Select-Object -First 1
    if (!$app) { throw "no window has '$title' in its title" }
    [Win]::Front($app.MainWindowHandle); Pump 300
}

function Shot($name = 'last') {
    $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = New-Object Drawing.Bitmap $size.Width, $size.Height
    try {
        [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
        $picture.Save("C:\t\run\$name.png") # path-ok
        "picture: $name.png"
    } catch { "no picture: the screen is locked or off" }
}

# What `vm do` runs: an error ends it with 1, and there is a picture either way.
function Invoke-Do($block) {
    $code = 0
    Remove-Item C:\t\run\*.png # path-ok
    # The picture is taken after an `exit` in the block too.
    try { . $block } catch { $_ | Out-String; $code = 1 } finally { Pump 300; Shot }
    exit $code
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
    [Win]::Keys(0x5B, 0x11, 0x73); Pump 3000 # Win+Ctrl+F4: closes it, or an open clone would keep it
    $probe.WaitForExit()
}
