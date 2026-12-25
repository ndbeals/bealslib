# beals-platform

OS-neutral focus, window lists, monitors, input, session events, icons, processes, user and priority, for lghub-rs,
PCPanel-rs and alt-tab. Windows has the implementations. Linux has `focus`, `windows-list`,
`idle_time` and (KDE) `watch_attention` on [Wayland](#wayland), [`icons`](#icons-on-linux), `watch_session` from
[logind](#session-events-on-linux), and `process_stats`. Otherwise each neutral call off Windows returns
`Unsupported` (`run_elevated`, `start_unelevated`, `send_input` and `close_window` as an `io::Error` of that kind; `user_id`, `is_elevated`, `sync_file` and `stderr_takes_colour` work everywhere; `raise_process` and
`make_thread_urgent` return a `Report` with a warning instead; `attach_parent_console` does nothing,
because output works there already), so an app compiles everywhere and
falls back on its own.

Not on crates.io: use a git dependency with a tag. No feature is on by default, and each builds
alone:

| Feature | Adds |
|---|---|
| `processes` | `processes()`, `process_stats()` (this process's memory, CPU time, threads and handles) |
| `priority` | `raise_process`, `make_thread_urgent` (`Urgency` says whether the OS may hold the thread back when the CPU is busy) |
| `windows-list` (enables `processes`) | `app_windows`, `watch_windows` |
| `focus` (enables `windows-list`, `priority`, `input`) | `focused`, `watch_focus`, [`activate`, `close_window`](#bringing-a-window-to-the-front-on-windows) |
| `input` | [`send_input`](#sending-input-on-windows): keys, text, mouse buttons and the wheel |
| `monitors` | [`monitors`, `monitor_under_mouse`, `monitor_of_window`](#monitors-on-windows): name, bounds, work area, scale, which is primary |
| `icons` | `window_icon`, `app_icon` (by app id; on Windows, packaged Store apps only), `exe_icon`, `default_icon`: plain BGRA pixels |
| `session` (enables `windows-list`) | `watch_session`, `idle_time` (the time since the last keyboard or mouse input), `watch_attention` (apps that ask for attention: a taskbar flash on Windows, on Linux only on KDE) |

No feature is needed for `windows::MessageLoop` (see [below](#a-trays-message-loop-on-windows)), `Process`,
`exe_of_pid(pid)`, `run_elevated(program, args)` (runs a program as
administrator after Windows' prompt, and waits for its exit code),
[`start_unelevated(program, args, folder)`](#without-admin-rights-from-an-elevated-app-on-windows), `attach_parent_console()`,
`stderr_takes_colour()` (turns colour codes on in an older Windows console) and `sync_file(&file)`
(`sync_all`, also on macOS network volumes that refuse it). `exe_of_pid` reads a process's program path
through a query-only handle: it never asks for the right to end the process, which anti-cheat
software watches for (`Process::open` does ask).

```toml
[dependencies]
beals-platform = { git = "https://github.com/ndbeals/bealslib", tag = "vX.Y.Z", features = ["focus", "session"] } # the newest tag
```

The crates use `windows` 0.101 and `windows-registry` 0.101. An app that uses the same versions builds
one copy of each; another version also works, but is built beside it.

A watch runs on its own thread and stops when its `Watch` is dropped (also from inside its own
callback). After that the callback isn't called again; a call that is running goes on, and the
drop waits for it, at most 5 s. Past that (a callback that waits for the thread dropping the watch,
or on Windows a focus watch with `FocusFilter::AppWindows` waiting for a hung Explorer) the drop
returns, and the thread is left to finish the call, drop the callback and end. A callback must
return; an app that exits meanwhile skips that cleanup.
A watch ends by itself if the callback panics, or if the Wayland compositor or (for a session watch) the system bus ends: `watch.is_running()` is false then, and a new
watch takes its place. `watch.missing()` names the events it can't deliver; log it. A `Hold` in a session event
keeps the OS waiting until the app drops it, or until the limit: `SLEEP_HOLD_LIMIT` (1.5 s) for
sleep, `ENDING_HOLD_LIMIT` (4.5 s) for log-off and shutdown. Never hold longer than that. A `Hold` can
go to another thread or into an async task, so drop it when the work ends rather than after a fixed
wait: `tokio::spawn(async move { lights_off().await; drop(hold) })`.

**Rule:** keep `ENDING_HOLD_LIMIT` equal to `beals-daemon`'s `LOGOFF_LIMIT` (4.5 s), so a stop plan
that fits the daemon's limit also fits the hold.

The types an app only reads (`App`, `Window`, `Focused`, `Backends`, and the events) are
`#[non_exhaustive]`, so a new field or event doesn't stop it from compiling: a `match` needs a `_` arm.

## Wayland

| | Compositors with `wlr-foreign-toplevel-management` (Sway, Hyprland, labwc, niri, river, Wayfire) | KDE Plasma 6 |
|---|---|---|
| `App::pid`, `App::exe` | `None`: an app is known by its `app_id` only | yes |
| order of `app_windows` | the most recently focused first, as far as known since the first call | z-order |
| `on_current_desktop` | `None` | yes, also with a desktop for each screen |
| `watch_attention` | `Unsupported` | when a window begins to ask |
| panels and launchers in front | no window (`None`) | their window, or none |

On others, such as GNOME, the calls return `Unsupported`, which names what is missing. No X11.

- KDE before 6.8 shows its windows only to a program whose `.desktop` file, installed with the program's path in
  `Exec`, has `X-KDE-Wayland-Interfaces=org_kde_plasma_window_management`. Since 6.8 every program sees them,
  except in a sandbox (Flatpak, snap), where there is nothing to ask for.
- KDE calls that protocol an implementation detail that regular programs must not use, and may change it.
- `idle_time` is zero until there has been no input for 1 s, and counts from the process's first call at the earliest: call
  it once at the start. It needs `ext_idle_notifier_v1`, not a backend for windows. With version 1 of that (Sway 1.10,
  KDE 6.3) it stays zero while a program keeps the screen on, such as a video player.
- This process's own windows are listed too.
- The process keeps one connection of its own, so a `WindowId` is the same window in every call and watch. The
  first call makes it, and waits at most 1 s for the compositor. If the compositor ends, so do the watches; the
  next call connects again, and windows get new ids.

To add a compositor, write a module like `src/platform/wayland/wlr.rs` that feeds `Model`, and add it to
`BACKENDS` (`src/platform/wayland/mod.rs`). `mise run test-wayland` runs the same tests on a headless Sway and
KWin in Docker.

## Icons on Linux

- **`app_icon`** reads the app's `.desktop` file and finds its icon in the user's theme (KDE's setting, then GTK's, then
  `breeze`, `Adwaita` and `hicolor`). PNG and SVG; an SVG has exactly the size asked for. No XPM, and no text in an SVG.
- **`exe_icon`** looks for an app that starts a program of that file name, so `app_icon` is surer. A program that a wrapper
  script starts under another name has none.
- **`window_icon`** is always `None`: Wayland doesn't show other apps' window icons.

Nothing is cached, and each call reads the theme's files again: keep what it gives.

## Session events on Linux

`watch_session` asks logind (systemd's, or elogind) over the system bus.

- **`Locked`** follows the session's `LockedHint`, which the lock screen sets. KDE's does; swaylock and hyprlock don't, so with
  them no `Locked` comes. logind's `Lock` signal isn't used: it asks for a lock, which needn't follow, and nothing
  would tell of the unlock.
- **`Sleeping` and `Ending`** hold a delay lock of logind's, taken before they are needed. logind itself waits at most
  `InhibitDelayMaxSec`, 5 s unless the PC's owner changed it. If it refuses the lock, the events still come, but
  their holds keep nothing waiting. The locks come a moment after `watch_session` returns.
- **`Ending`** comes for a shutdown or restart. A log-off has no event: the desktop just ends.
- **Never delivered:** `DisplayOn`, and `Locked` when the user has no session. `missing()` names them.

`mise run test-wayland` also tests this, against python-dbusmock's logind on a bus of its own.

## lghub-rs: focus into a channel, lights off on lock and sleep

```no_run
use std::sync::mpsc;

use beals_platform::{FocusFilter, SessionEvent, watch_focus, watch_session};

// lghub-rs sends into a tokio unbounded channel; `send` is the same call.
let (tx, _rx) = mpsc::channel();
let _focus = match watch_focus(FocusFilter::All, move |focused| {
    let _ = tx.send(focused);
}) {
    Ok(watch) => Some(watch),
    // No backend: the app keeps its own poll.
    Err(unsupported) => {
        eprintln!("focus watch: {unsupported}; polling instead");
        None
    }
};

// The callback must return quickly: the lights thread does the work, and drops each hold after.
let (events, session_events) = mpsc::channel();
let _session = watch_session(move |event| {
    let _ = events.send(event);
});
std::thread::spawn(move || {
    for event in session_events {
        match event {
            SessionEvent::Locked(true) => { /* lights off */ }
            SessionEvent::Sleeping(hold) => {
                /* lights off, then let the PC sleep */
                drop(hold);
            }
            _ => {}
        }
    }
});
```

## PCPanel-rs: the foreground app by name, a clean stop at log-off

```no_run
use std::sync::mpsc;

use beals_platform::{FocusFilter, SessionEvent, watch_focus, watch_session};

let _focus = watch_focus(FocusFilter::AppWindows, |focused| {
    if let Some(app) = focused.and_then(|f| f.app) {
        println!("in front: {}", app.name);
    }
});

// The callback only hands the hold over; the thread that stops the daemon drops it after.
let (holds, held) = mpsc::channel();
let session = watch_session(move |event| {
    if let SessionEvent::Ending(hold) = event {
        let _ = holds.send(hold);
    }
});
std::thread::spawn(move || {
    for hold in held {
        // Stop the daemon, then let Windows go on. With beals-daemon, call
        // `Shutdown::request_holding` in the callback instead; it keeps the hold for you.
        drop(hold);
    }
});
if let Ok(watch) = &session {
    eprintln!("session events not delivered: {:?}", watch.missing());
}

// Apps that ask for attention: on Windows, by a flash of their taskbar button.
let _attention = beals_platform::watch_attention(|app| println!("{} wants attention", app.name));
```

## alt-tab: the window list and its events on its own thread

```no_run
use beals_platform::{WindowEvent, app_windows};

// The list thread pumps messages, so the hook can run there. A panic in the callback is caught
// and posts `WM_QUIT` to the thread that installed the hook, so on an app's own thread it ends
// that thread's message loop, and the callback gets no more events. An app whose loop must go on
// catches panics inside the callback.
#[cfg(windows)]
let mut reader = beals_platform::windows::FactsReader::new();
#[cfg(windows)]
let _hook = beals_platform::windows::WindowEventHook::install(move |event| match event {
    WindowEvent::Appeared(id) | WindowEvent::DetailsChanged(id) => {
        // `listed` takes the facts read for this window, as alt-tab's list does.
        let _ = beals_platform::windows::listed(&reader.facts(id));
    }
    _ => {}
});

let _windows = app_windows();

let report = beals_platform::raise_process(64 << 20);
eprintln!("{:?}", report.warnings);
#[cfg(windows)]
eprintln!("{:?}", beals_platform::windows::raise_gpu_priority().warnings);
```

## A tray's message loop on Windows

The `tray-icon` crate needs a message loop on the icon's thread and doesn't bring one:

```no_run
# #[cfg(windows)]
# fn main() -> std::io::Result<()> {
use beals_platform::windows::MessageLoop;

let main = MessageLoop::new();
let (handle, (tips, new_tips)) = (main.handle(), std::sync::mpsc::channel::<String>());
std::thread::spawn(move || {
    let _ = tips.send("running".into());
    handle.wake();
    // ... and to end it:
    handle.quit();
});
// Build the icon here, on this thread.
main.run(|| {
    for tip in new_tips.try_iter() { /* icon.set_tooltip(Some(tip)) */ }
    // Also look at `TrayIconEvent::receiver()` and `MenuEvent::receiver()`.
})
# }
# #[cfg(not(windows))]
# fn main() {}
```

While the icon's menu is open, a wake or quit waits until it closes.

## Bringing a window to the front, on Windows

```no_run
use std::time::Duration;

use beals_platform::{Activate, activate, app_windows};

let how = Activate { restore: true, tap_alt: true, wait: Duration::from_millis(200) };
let windows = app_windows().unwrap_or_default();
if let Some(window) = windows.iter().find(|w| w.app.name.eq_ignore_ascii_case("spotify.exe")) {
    // It has closed, it hangs, or it isn't in front after all.
    if let Err(why) = activate(window.id, how) {
        eprintln!("{why}");
    }
}
// `close_window(window.id)` asks one to close, as its X would.
```

- **`tap_alt`**: Windows lets a program change the window in front only while the user is using that program. PCPanel-rs, in the
  background, needs the tap. alt-tab has the user's keys and sends a key of its own, so it leaves the tap out.
- The tap is Alt with an unassigned key inside it. Alt alone opens the menu of the window in front, and while a menu is open no window
  can come to the front.
- **Never works:** the tap while an elevated program is in front and the app isn't elevated. That gives `NotInFront`.
- An app counts as hung once it hasn't looked at its messages for 5 s. Before that, the wait ends it.

## Monitors, on Windows

```no_run
# #[cfg(feature = "monitors")]
if let Ok(Some(monitor)) = beals_platform::monitor_under_mouse() {
    // The top right corner of what the taskbar leaves free.
    let free = monitor.work_area;
    println!("{} at {}, {}", monitor.name, free.x + free.width, free.y);
    // GPUI's `DisplayId` on Windows, or the `HMONITOR` for other calls.
    #[cfg(windows)]
    let _ = beals_platform::windows::hmonitor(monitor.id);
}
```

`scale` and the pixels are those that Windows shows this process. GPUI makes a process DPI-aware for each monitor; before that, or without
it, they are scaled.

## Sending input, on Windows

```no_run
use beals_platform::{Input, send_input};

let (ctrl, v) = (0xA2, 0x56);
let key = |vk, down| Input::Key { vk, down };
send_input(&[key(ctrl, true), key(v, true), key(v, false), key(ctrl, false)])?;
send_input(&[Input::Text("Grüße\n")])?;
# Ok::<(), std::io::Error>(())
```

It is one `SendInput` call. Names of keys, the order of releases after an error, and a thread for it (see
[below](#which-urgency)) are the app's.

## Without admin rights from an elevated app, on Windows

```no_run
# fn main() -> std::io::Result<()> {
use std::io::ErrorKind;

let exe = std::env::current_exe()?;
let folder = exe.parent().unwrap_or(&exe);
match beals_platform::start_unelevated(&exe, &["--settings", "--config", "my config.toml"], folder) {
    Ok(pid) => println!("started {pid}"),
    // At sign-in the desktop comes later than an elevated autostart entry: try again a little later.
    Err(e) if e.kind() == ErrorKind::NotConnected => {}
    // The desktop has admin rights too (UAC is off), or is another user's.
    Err(e) if e.kind() == ErrorKind::PermissionDenied => eprintln!("{e}"),
    Err(e) => return Err(e),
}
# Ok(())
# }
```

The program becomes a child of Explorer, whose rights are looked at first
([Microsoft's way](https://devblogs.microsoft.com/oldnewthing/20190425-00/?p=102443)). It never starts with admin rights instead. An app
that isn't elevated can call it as well. If the new program should bring its own window to the front, call `AllowSetForegroundWindow` with
the process id.

## Which `Urgency`?

| Thread | Use |
|---|---|
| Low-level keyboard or mouse hook | `Unthrottled`, on a thread of its own that returns at once |
| Sends input, or handles a button press | `Unthrottled`, on a thread of its own |
| Focus watch | Nothing to do: `watch_focus` uses `Throttled` for its thread, since your callback runs there |
| Works for long, or may spin | Neither: leave it at normal. `Throttled` if it must also keep up, such as audio |

Measured on one Windows 10 PC ([report](../../docs/research/windows-thread-priorities.md)):

- **Every CPU busy with normal threads:** `Unthrottled` threads woke on time. `Throttled` ones were 0.5 to 3 ms late 1 time in
  5.
- **Games or audio (MMCSS) on most CPUs:** the other way round. `Unthrottled` threads were up to 9 ms late.
- **Threads at priority 15 on most CPUs:** `Unthrottled` ones were up to 0.2 s late, `Throttled` ones 2.5 ms. If the worst
  case matters more to you than a frequent 1 to 3 ms, use `Throttled`.
- **`raise_process`** gives its calling thread the same priority as `Unthrottled`. Don't let that thread spin.
- **Neither helps** when a call waits for something a normal thread holds.

Icons: the window's own, then its app's, then its exe's. The windows of packaged apps (Calculator, Clock,
Settings) have none and belong to `ApplicationFrameHost.exe`, so only `app_icon` finds theirs. PCPanel-rs
needs just the last two. They aren't cached here. Each call initialises COM for itself:

```no_run
use std::time::Duration;

use beals_platform::{app_icon, default_icon, exe_icon, window_icon};

let mut budget = Duration::from_millis(100); // for all windows together
for window in beals_platform::app_windows().unwrap_or_default() {
    let icon = window_icon(window.id, &mut budget)
        .ok()
        .flatten()
        .or_else(|| app_icon(window.app.id.as_deref()?, 48).ok()?)
        .or_else(|| exe_icon(window.app.exe.as_deref()?, 48).ok()?)
        .or_else(|| default_icon(48).ok()?);
    let _ = icon;
}
```

`process_stats()` has the numbers of alt-tab's `process_sample` and `thread_count`. A number that can't be
read is `None` instead of 0, and CPU times are `Duration`s:

```no_run
let stats = beals_platform::process_stats().unwrap_or_default();
let working_set = stats.memory.unwrap_or(0);
let cpu_user_ms = stats.cpu_user.unwrap_or_default().as_millis();
# let _ = (working_set, cpu_user_ms);
```

`windows::facts(id)` reads one window. `windows::FactsReader` reads the same for many: it keeps the
virtual desktop object, and the COM initialisation it needs, for as long as it lives, and makes the
object again when Explorer restarts. It stays on the thread that made it. On a thread without COM it
joins the multithreaded apartment, so initialise COM first if the thread must be single-threaded.
