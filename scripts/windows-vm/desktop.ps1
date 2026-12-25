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

# Runs the probe until it has ended, while the windows here go on. $meanwhile runs once it has started.
function Invoke-Probe($meanwhile) {
    $probe = Start-Process C:\t\probe.exe -ArgumentList $args -WindowStyle Hidden -PassThru # path-ok
    if ($meanwhile) { & $meanwhile }
    while (!$probe.HasExited) { Pump 50 }
    Pump 300
}

# What a program in the background can do with a window that another covers, with a minimized one, and with one of an app that hangs.
# The Alt that it taps must open no menu.
function Test-Activate($log) {
    $hangs = '. C:\t\desktop.ps1; $w = Window T-Hung; Pump 500; for (;;) {}' # path-ok
    $hung = Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', $hangs -NoNewWindow -PassThru
    $other = Start-Process winver -PassThru
    $a = Window 'T-A'; Pump 9000 # Windows calls an app hung after 5 s.
    $hung.Refresh(); $other.Refresh()
    Say "windows $($a.Handle) $($hung.MainWindowHandle) $($other.MainWindowHandle)"
    foreach ($try in ('plain', 'Normal'), ('tap', 'Normal'), ('tap', 'Normal'), ('tap', 'Minimized')) {
        Invoke-Probe {
            $a.WindowState = $try[1]; Pump 500
            [Win]::Front($other.MainWindowHandle); Pump 500
            if ([Win]::GetForegroundWindow() -ne $other.MainWindowHandle) { Say 'the other window is not in front'; exit 1 }
        } activate $log $try[0] $a.Handle
        Say "$try $([Win]::GetForegroundWindow() -eq $a.Handle) $($a.WindowState)"
    }
    Invoke-Probe $null activate $log tap $hung.MainWindowHandle
    Stop-Process $hung.Id
    Invoke-Probe $null activate $log tap $hung.MainWindowHandle

    $menu = Window 'T-Menu'
    $menu.Menu = New-Object Windows.Forms.MainMenu
    [void]$menu.Menu.MenuItems.Add('File')
    $menu.add_MenuStart({ $script:menus++ })
    Invoke-Probe { [Win]::Front($menu.Handle) } activate $log tap $a.Handle
    Invoke-Probe $null close $log $other.MainWindowHandle
    Say "closed $($other.HasExited), menus opened $([int]$script:menus)"
}

# What arrives in a text box of the keys, clicks and the wheel that another program sends.
function Test-Typing($log) {
    $form = Window 'T-Type'
    $box = New-Object Windows.Forms.TextBox -Property @{ Multiline = $true; AcceptsTab = $true; Dock = 'Fill' }
    $form.Controls.Add($box); [void]$box.Focus()
    # What a handler puts out is lost, so it is kept for the end.
    $script:seen = @()
    $box.add_MouseDown({ $script:seen += "button $($_.Button)" })
    $box.add_MouseWheel({ $script:seen += "wheel $($_.Delta)" })
    [Win]::Front($form.Handle); Pump 500
    [Windows.Forms.Cursor]::Position = $box.PointToScreen((New-Object Drawing.Point 50, 50)); Pump 300
    Invoke-Probe $null type $log
    $script:seen | ForEach-Object { Say $_ }
    Say "text $(($box.Text.ToCharArray() | ForEach-Object { '{0:x}' -f [int]$_ }) -join ' ')"
}

# A program without admin rights from this elevated one: from the desktop, and from none that then comes back.
function Test-Unelevated($log) {
    foreach ($desktop in 'there', 'gone') {
        if ($desktop -eq 'gone') { Stop-Process -Name explorer -Force }
        Say $desktop
        Start-Process "$env:ProgramFiles\beals-probe\probe.exe" -ArgumentList 'unelevated', $log, $env:windir -WindowStyle Hidden -Wait
        Pump 1500
    }
    Pump 8000
}

function Test-Monitors($log) {
    function Area($name, $a) { "${name}: Area { x: $($a.X), y: $($a.Y), width: $($a.Width), height: $($a.Height) }" }
    Invoke-Probe $null monitors $log
    foreach ($s in [Windows.Forms.Screen]::AllScreens) {
        $areas = "$(Area bounds $s.Bounds), $(Area work_area $s.WorkingArea)"
        Say "Monitor { name: ""$($s.DeviceName -replace '\\', '\\')"", $areas, scale: 1.0, primary: $("$($s.Primary)".ToLower()) }"
    }
}
