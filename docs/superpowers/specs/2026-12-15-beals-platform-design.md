# beals-platform: design

2026-12-15. Status: approved 2026-12-15. Candidate #8 in [candidates.md](../../candidates.md).

## Intent

All three apps ask the OS the same kinds of questions and each answers them with its own Windows code:

- which app is in front, and when that changes
- which apps have windows, and which processes are running
- when the session locks, the PC sleeps or wakes, the display turns off, or the user logs off
- who the user is and whether the process runs as administrator
- how to make a process or thread react in time at 100% CPU
- how a GUI-subsystem daemon shows its output in the terminal that started it

The copies have drifted. lghub-rs and PCPanel-rs hear the same events in different ways, and the
user's SID is read in five places, two of them already in bealslib.

`beals-platform` is one crate that holds one copy. Its interface describes desktop events and queries in
terms that hold on every OS. How an OS hears them, and the extra data it has, stay behind that
interface. Only Windows is implemented now. The apps switch to the crate later, as a separate
request.

## Goals

- One crate, `crates/beals-platform`, with an OS-neutral interface and a Windows implementation.
- The interface is checked on paper against macOS and Linux (X11, the Wayland ways, systemd-logind),
  so adding those later doesn't change it (see Other OSes).
- Each OS can have several ways (backends) to hear the same thing. Wayland needs this: focus and
  window lists have no single standard. The crate picks the backend the first time a kind of query
  or watch is used. The kind's first backend is kept for the life of the process once it has worked;
  after a fallback or a failure, which may have passed, the next one probes again.
- Things that exist only on one OS are fine. They live in a per-OS module (`beals_platform::windows`), so
  using them from another OS is a compile error, not a silent no-op.
- No `windows`-crate types in the public interface.
- One copy of the user SID and elevation check: `beals-instance` and `beals-files` use this crate's.
- MIT, in this repo, used through a git tag, not published to crates.io (as for beals-files).

## Non-goals

- Anything but asking the OS or hearing from it. App logic built on top (profile choice, light rules,
  the switcher's ordering) stays in the apps, so the crate doesn't become a catch-all.
- macOS and Linux implementations. On those OSes the neutral calls return `Unsupported`, except the
  user and elevation calls, which already work there (moved from `beals-instance`).
- Acting on the desktop: bringing a window to the front, sending input, ending programs by name
  (PCPanel-rs `os/windows.rs` `focus_app`, `os/end.rs`, `os/keys.rs`). Ending one process after
  checking it is the one that was listed is in scope (`Process::end_if_same`).
- alt-tab's keyboard hook (`hook.rs`), its Explorer comparison (`shell.rs`), its most-recent ordering
  (`list/model.rs` apart from `listed`), icons (#9), autostart and `run_elevated` (#10).
- Moving `beals-daemon`'s process checks (`force_stop`) onto this crate. Done for Windows since
  (`c9371c5`); Linux and macOS are still a follow-up.
- Changing PCPanel-rs, lghub-rs or alt-tab.

## Anti-goals

- **A hook that blocks.** No hook shares a thread with code that waits. The session window waits on
  purpose (sleep and logoff holds), so the focus hook and window events never run on its thread.
- **An event that silently never comes.** A watch that can deliver nothing fails to start with
  `Unsupported` and the backends it tried. A watch that can deliver only some of its kinds starts, and
  names the missing kinds (`Watch::missing()`), so the app logs or refuses. lghub-rs polls when focus
  fails to start; PCPanel-rs runs on without display events when their registration fails, as today.
- **A switch-over that changes behaviour.** For the same input, the crate gives each app the values it
  gets today: lghub-rs's full path with the file-name fallback, PCPanel-rs's lock polling and resume
  rechecks, alt-tab's listing rule and its "elevated if the check fails" default.

## Approaches

### Crate split

| | Shape | Why / why not |
|---|---|---|
| **A (chosen)** | One crate with features, like beals-files | One dependency and one template entry. An app that only needs the SID doesn't build the event code. |
| B | Several small crates (events, windows, processes, user, priority) | Five of everything to version and keep in step. |
| C | Fold pieces into the existing crates | alt-tab would pull in `beals-instance` (folders, locks) just for a SID. |

Named `beals-platform` (chosen by the user), not `beals-desktop`, `beals-os` or `beals-session`: daemons
with no desktop use the user, process and priority parts too, and alt-tab already calls its crate for
this job `alt-tab-platform`.

### Which OSes now

| | Shape | Why / why not |
|---|---|---|
| **A (chosen by the user)** | Neutral interface, Windows implementation, other OSes checked on paper | All three apps are Windows-only today. About 2 days. |
| B | Windows, macOS and Linux now | About 5 to 6 days, adds `zbus` and `objc2`, macOS testable only in CI. |

### How Windows hears each thing

| Thing | Mechanism | Why |
|---|---|---|
| Focus | WinEvent hook (`SetWinEventHook`, out of context) | alt-tab needs six window events and only WinEvent gives them, so one mechanism serves all three apps. It doesn't depend on Explorer. |
| Window events (alt-tab) | The same WinEvent hook, more event ranges | As above. |
| Lock, sleep/wake, display, logoff | One hidden top-level window (not message-only) | Windows only sends these to a window. Message-only windows get no power broadcasts. |
| Taskbar flash (PCPanel-rs) | Shell hook on the same hidden window, opt-in, in `beals_platform::windows` | WinEvent has no flash event. |

PCPanel-rs moves its focus from the shell hook to the WinEvent hook. The shell hook stays only for flash.

### Threads

| | Shape | Why / why not |
|---|---|---|
| **Separate (chosen)** | The focus hook and the session window each get their own thread | The session window blocks for holds (up to 4.5 s at logoff) and focus events would wait. The focus thread runs urgent (MMCSS); the session window doesn't need to. |
| Shared | One thread for both | Saves one idle thread, nothing else. |

alt-tab installs the window-event hook on its own thread instead (see Window events), because it
applies events between COM calls on that thread.

## Where the code comes from

Read-only sources. "lg" is `../lghub-rs/crates/lghub-daemon/src/`, "pc" is
`../PCPanel-rs/crates/pcpanel-daemon/src/`, "at" is `../alt-tab/crates/alt-tab-windows/src/`.

| Part | Start from | Also take | Fix while porting |
|---|---|---|---|
| Focus hook | lg `focus_hook_win.rs`, `focus_win.rs` | at `list/thread.rs` `hook_events`, `on_event` (top-level filter, skip own process, queue and wake) | M7 (below) |
| Focus fallback (poll) | lg `main.rs` 378-407, `focus.rs` | | |
| Session window | pc `system_win.rs` (lock poll, resume rechecks, clock jump, display state) | pc `session_win.rs` (logoff wait); lg `session_win.rs` (suspend hold) | M24, M25 |
| Window list | at `list/model.rs` `Facts`, `listed`; at `list/thread.rs` `facts`; at `windows.rs` `top_level`, `cloaked`, `title`, `Desktops`, `app_id`, process start time | lg `procs_win.rs` `on_taskbar` and pc `os/windows.rs` `alt_tab_style` are replaced by `listed` | |
| Processes | lg `procs_win.rs` (ToolHelp list, `name_of`, identity-checked end) | lghub-ipc `win32.rs` `Process` (open, path, start time, terminate) | M7 |
| User, elevation | beals-instance `platform/windows.rs` and `platform/unix.rs` | alt-tab `tasks.rs` default on failure | |
| Priority | lg `priority_win.rs` | at `platform.rs` 134-196 (GPU priority, warnings returned) | |
| Console attach | lg `console_win.rs` (identical in pc) | | |

Known issues to fix while porting, from PCPanel-rs's `docs/superpowers/specs/2026-12-03-codebase-review.md`
(all three still present in the source):

- **M7:** `focus_win.rs` allocates a zeroed 64 KB buffer per window looked at. Try a 1024-unit buffer
  first and fall back to 32 768, as alt-tab's `windows.rs` `path` does.
- **M24:** `system_win.rs` `close()` unregisters session notifications after destroying the window.
  Unregister first.
- **M25:** `system_win.rs` opens the input desktop once a second for ever, because the reading is
  taken before `Recheck::sample` checks whether a recheck is pending. Check first.

lghub-rs's `docs/shortcut-debt.md` lists its 500 ms suspend wait as a shortcut. The hold (below)
replaces it.

## The interface

Names are a sketch; exact types and names are the builder's.

### Shared types

```rust
/// An app, as far as the OS lets us see it. Wayland protocols give no pid; Windows can't read a
/// protected process's path.
pub struct App {
    pub pid: Option<u32>,
    pub exe: Option<PathBuf>,
    pub name: String,        // file name ("game2.exe"); the app id where there is no file
    pub id: Option<String>,  // Windows AUMID, macOS bundle id, Wayland app_id
}

/// A window, by the OS's own number. Compared, hashed, sent between threads; no meaning to the app.
pub struct WindowId(/* opaque */);

pub struct Unsupported { pub tried: Vec<&'static str> }  // the backends tried and why each failed
```

`beals_platform::windows::hwnd(WindowId) -> isize` and its inverse give apps the raw handle, which they turn
into their own `windows` crate version's `HWND`.

### Watches

Each watch runs a backend on a thread and calls the app's callback there. Dropping the `Watch` stops
the thread and waits for it (posting `WM_QUIT` on Windows, as alt-tab's `WindowListHandle` does), at most
5 s: past that it leaves the thread behind, which ends once the callback returns.

```rust
pub fn watch_focus(on: impl FnMut(Option<Focused>) + Send + 'static) -> Result<Watch, Unsupported>;
pub fn watch_session(on: impl FnMut(SessionEvent) + Send + 'static) -> Result<Watch, Unsupported>;
pub fn watch_windows(on: impl FnMut(WindowEvent) + Send + 'static) -> Result<Watch, Unsupported>;
impl Watch { pub fn backend(&self) -> &'static str }
pub fn backends() -> Backends;  // the backend chosen for each kind, or why none was (for logs)
impl Watch { pub fn missing(&self) -> &[EventKind] }  // kinds this watch can't deliver here
```

- **Partial support** (my call, after the builder check): a watch starts when its backend starts and
  can deliver at least one kind. Kinds it can't deliver (display events when Windows refuses their
  registration; focus on a Wayland backend that only lists windows) are in `missing()`. Lock state
  delivered by polling counts as delivered.

- **Backend choice:** per kind (focus, session, windows), the first use probes the OS's backends in
  order and stores the winner (or `Unsupported`) for the process. Every later query and watch of that
  kind uses the stored choice if it is the first in that order, and probes again if not. A backend that later fails returns its error; the crate
  does not fall through to the next one. Tests can pick a backend explicitly, without the cache.

- The callback is plain, so the crate needs no async runtime. lghub-rs and PCPanel-rs forward into a
  tokio channel, alt-tab into its `futures` channel.
- The callback must return quickly. A hold (below) is the only way to make the OS wait.
- `Focused { window: Option<WindowId>, app: Option<App> }`. `None` means no window is in front.
  `app` is `None` when the process can't be named at all.
- Focus backends on Windows, in probe order: the WinEvent hook, then polling `focused()` once a second
  (lghub-rs's fallback). The poll backend exists on every OS that has `focused()`.
- The focus thread makes itself urgent (`make_thread_urgent`), as lghub-rs's does.
- **Which windows count** (my call, after the builder check): `watch_focus` takes a filter.
  - `All` (lghub-rs today): every foreground change, including the taskbar, Start and the desktop,
    which name `explorer.exe` or the Start menu's host.
  - `AppWindows` (for PCPanel-rs): only windows `listed` accepts, after moving an owned window to its
    root owner (alt-tab's rule); other changes are dropped. This stands in for the shell hook, which
    only fired for the shell's app windows, so PCPanel-rs keeps its values for app windows. Owned
    dialogs now report their owner's app instead of firing on their own: a small difference, accepted.

### Session events

```rust
pub enum SessionEvent {
    Locked(bool),
    Sleeping(Hold),   // the PC is about to sleep
    Woke,
    DisplayOn(bool),  // dimmed counts as on
    Ending(Hold),     // logoff or shutdown
}
```

- **`Hold`:** the OS waits until the app drops it, or until the limit, whichever comes first. This
  replaces lghub-rs's fixed 500 ms sleep and PCPanel-rs's `session_win::finished()`.
  - Limits (my call): `SLEEP_HOLD_LIMIT` 1.5 s, `ENDING_HOLD_LIMIT` 4.5 s. 4.5 s is below Windows'
    5 s "apps are preventing sign-out" screen and equals `beals-daemon`'s `LOGOFF_LIMIT`. The crates
    stay independent; the README says to keep them equal.
  - An app wires `Ending` to `beals-daemon`'s `Shutdown`: request the stop, keep the hold until the
    stop plan has run. The README shows this.
- `WM_QUERYENDSESSION` is always allowed: the crate never blocks a logoff.
- After waking, the lock state is read again and sent, because Windows may have locked on the way to
  sleep (PCPanel-rs). A clock jump over 10 s between ticks counts as a missed wake.
- If session notifications can't be registered, the lock state is polled from the input desktop
  (three equal readings in a row, never "locked" before one "unlocked"), and registration is retried
  every 5 s (PCPanel-rs).
- `beals_platform::windows::watch_flash(on: impl FnMut(App))` is the taskbar-flash event, Windows only.
  It is a separate watch that also uses a hidden window and the shell hook.

### Window events and the window list

```rust
pub enum WindowEvent {
    Focused(WindowId),
    Appeared(WindowId),        // created, shown, or moved to/from another virtual desktop: re-check it
    Gone(WindowId),            // destroyed or hidden
    TitleChanged(WindowId),
    DetailsChanged(WindowId),  // minimized, restored, moved or resized
}

pub fn app_windows() -> Result<Vec<Window>, Unsupported>;  // the windows a task switcher would show
pub fn focused() -> Result<Option<Focused>, Unsupported>;

pub struct Window {
    pub id: WindowId,
    pub app: App,
    pub title: String,           // private: never log it (its `Debug` prints `<private>`)
    pub minimized: bool,
    pub on_current_desktop: Option<bool>,
    pub started: Option<SystemTime>, // the process's start time, so a reused id is told apart
}
```

- These events map one to one onto what alt-tab's `List::apply` does today: foreground; destroy or
  hide; create, show, cloak or uncloak; title change; minimize, move or resize.
- Only top-level windows, never this process's own (alt-tab's filter).
- `app_windows()` uses alt-tab's `listed` rule: visible; `WS_EX_APPWINDOW`, or unowned and not a tool
  window; not this process; not cloaked, except cloaked by the shell for another virtual desktop.
  Order is the OS's z-order. lghub-rs groups the result by exe for its `running_apps`; PCPanel-rs
  filters it by app name.
- Windows only: `beals_platform::windows::Facts` and `listed(&Facts)` stay public, because alt-tab's model
  logs the facts behind each mismatch.
- **alt-tab's own thread:** `beals_platform::windows::WindowEventHook::install(events, on)` installs the hook
  on the calling thread, which must run a message loop. The callback gets the same `WindowEvent`s,
  on that thread. Dropping the guard unhooks. `watch_windows` and `watch_focus` are built on it.
- Virtual-desktop and AUMID reads need COM. The crate initialises COM on the threads it owns. On a
  caller's thread, `app_windows()` works with COM already initialised, or leaves
  `on_current_desktop` and `app.id` as `None` (the builder chooses how to detect that).

### Processes

```rust
pub fn processes() -> Result<Vec<ProcessEntry>, Unsupported>;  // pid and file name; cheap
pub fn exe_of_pid(pid: u32) -> io::Result<PathBuf>;           // query-only: never asks to end the process (anti-cheat)
pub struct Process;                                            // an open process, pinned while held
impl Process {
    pub fn open(pid: u32) -> io::Result<Process>;
    pub fn exe(&self) -> io::Result<PathBuf>;
    pub fn started(&self) -> io::Result<SystemTime>;
    pub fn end_if_same(&self, exe: &Path) -> io::Result<bool>;  // reads the path through this handle first
}
```

`App` for a process whose path can't be read takes its name from `processes()` (lghub-rs's fix).

### User

```rust
pub fn user_id() -> io::Result<String>;  // the SID on Windows (cached), the uid on Unix
pub fn is_elevated() -> io::Result<bool>;  // admin token on Windows, effective uid 0 on Unix
```

`is_elevated` returns the error instead of picking a default, because the apps disagree: lghub-rs and
beals-instance treat a failed check as "not elevated", alt-tab as "elevated".

### Priority

```rust
pub fn raise_process(min_memory: usize) -> Report;  // HIGH class, EcoQoS opt-out, main thread HIGHEST, working-set floor
pub fn make_thread_urgent() -> Report;              // MMCSS "Pro Audio", else TIME_CRITICAL
pub struct Report { pub warnings: Vec<String>, pub notes: Vec<String> }
```

- The crate returns what happened and the app logs it (alt-tab's form). No logging dependency.
- `beals_platform::windows::raise_gpu_priority() -> Report` is alt-tab's GPU part, Windows only.
- On other OSes the report says "not supported on this OS" (macOS has QoS classes; a later build).

### Console (Windows only)

`beals_platform::windows::attach_parent_console()`, unchanged from lghub-rs: attach when stderr is missing
or is a console, never when it is redirected.

## What was built differently

- `Watch` is `Sync`, so an app can keep it in `Arc` state.
- The session and flash watches stop with a private message to their own window (`hidden.rs`), the others with a thread
  `WM_QUIT` (`msgloop::quit`). A message loop in the app's callback can lose either, so `msgloop::Stop`
  also sets a flag, and the thread ends its loop if that is set when a callback returns.
- `Process::query` opens without the right to end the process; only `Process::open` asks for it.
- The hold limit counts from when the message arrives, so the callback's own time is part of it.
- A foreground change to no window reaches the focus callback as `None`.

## Features

None on by default.

| Feature | Contents |
|---|---|
| (always) | `App`, `WindowId`, `Unsupported`, `user_id`, `is_elevated`, `Process`, `attach_parent_console` |
| `focus` | `watch_focus`, `focused` |
| `session` | `watch_session`, `watch_flash` |
| `windows-list` | `watch_windows`, `WindowEventHook`, `app_windows`, `Facts`, `listed` |
| `processes` | `processes` |
| `priority` | `raise_process`, `make_thread_urgent`, `raise_gpu_priority` |

`focus` uses `priority` for its urgent thread. Each feature enables the `windows` crate features it
needs.

## Changes to existing crates

- **beals-instance:** depends on `beals-platform` (no features). `user_sid` and `is_elevated` stay public
  with the same signatures: `user_sid` re-exports `beals_platform::user_id` on Windows, and `is_elevated`
  is `beals_platform::is_elevated().unwrap_or(false)`. Its own copies are deleted. Its `dacl_of` test
  helper stays.
- **beals-files:** depends on `beals-platform` on Windows and deletes its private `user_sid` copy.
- **beals-daemon:** no change in this build (see follow-ups).
- **beals-ipc** (another session's spec, `2026-12-15-beals-ipc-design.md`) uses
  `beals_instance::user_sid`. That keeps working: the name and signature stay, only the code behind
  them moves. Either build can land first.
- The follow-up "beals-files uses beals-instance's user SID" in
  `docs/superpowers/plans/2026-12-15-beals-instance-daemon-followups.md` is closed by this build
  (beals-files uses beals-platform instead).
- No tag has been cut, so these are not breaking for any app.

## Other OSes

Checked on paper (2026-12-15, by a research subagent reading the protocol and API docs; nothing
compiled). Each cell is a backend the interface must be able to hold. "No" marks an event the OS
backend can't deliver, so the watch reports `Unsupported` for it.

| | macOS | Linux X11 | Linux Wayland | systemd-logind |
|---|---|---|---|---|
| Focus | `NSWorkspaceDidActivateApplicationNotification` (`objc2-app-kit`) | `_NET_ACTIVE_WINDOW`, then `_NET_WM_PID` | See below | — |
| Window list | `CGWindowListCopyWindowInfo`; titles need Screen Recording permission | `_NET_CLIENT_LIST` | See below | — |
| Lock | `com.apple.screenIsLocked` distributed notices (undocumented) | Screensaver only | — | Session `Lock`/`Unlock`, `LockedHint`; or `org.freedesktop.ScreenSaver` `ActiveChanged` |
| Sleep, hold | `IORegisterForSystemPower`, `IOAllowPowerChange` (can delay) | — | — | `PrepareForSleep` plus a delay inhibitor lock (taken before the signal; max 5 s by default) |
| Display | `NSWorkspaceScreensDidSleepNotification` | DPMS has no events: poll | `wlr-output-power-management` mode events (wlroots compositors) | — |
| Ending, hold | `applicationShouldTerminate` returning "later" (unverified) | — | Desktop portal `Inhibit` (logout) | `PrepareForShutdown` plus a delay inhibitor lock |

Wayland focus and window lists, one backend each, probed in this order once per process:

| Backend | Focus | pid | Compositors |
|---|---|---|---|
| `wlr-foreign-toplevel-management` | yes (`activated`) | no | Sway, Hyprland, labwc, niri, river, Wayfire, Qtile |
| `cosmic-toplevel-info` | yes | no | COSMIC |
| `org_kde_plasma_window_management` | yes | yes | KWin (one client only; gating unverified) |
| Sway IPC, Hyprland IPC | yes | Sway yes; Hyprland unverified | Sway, Hyprland |
| `ext-foreign-toplevel-list` | **no** (list only) | no | most wlroots compositors and COSMIC |
| GNOME `org.gnome.Shell.Introspect` | rejected for ordinary apps (allow-list) | — | GNOME needs a Shell extension: unverified |
| XWayland `_NET_ACTIVE_WINDOW` | X11 windows only | yes | any |

What this means for the interface (all reflected above):

- `App.pid` and `App.exe` are optional; `App.id` carries Wayland's `app_id`.
- Several backends per OS, chosen once per process and reported by `backends()`.
- `Hold` maps onto IOKit and logind delay locks, which also end on a timeout.
- Lock, display and window events are observe-only everywhere, so they carry no hold.

## Libraries

- **Kept:** `windows` at the workspace's 0.101 (the apps use 0.62; with no `windows` types in the
  interface, they can call this crate before upgrading, at the cost of building two versions until
  they do). `rustix` and `libc` on Unix, moved with the user code.
- **Not adopted:**
  - `sysinfo`: lists processes but has no window filter, and compiles slowly (as decided in #4).
  - `active-win-pos-rs`, `x-win`: focus or window queries only, no events, no holds.
  - `windows-sys`: no gain over `windows`.
- **Later builds:** `zbus` (logind, portals, KDE), `objc2-app-kit` (`NSWorkspace`), `wayland-client`
  with `wayland-protocols-wlr` / `-plasma`.

## Constraints

- Layout follows the other crates: workspace lints, `[lints] workspace = true`, `mise run test` and
  `mise run lint`. `unsafe_code` is allowed only in per-OS platform files, with a `// SAFETY:`
  comment on every block.
- The build edits `Cargo.lock`, `mise.toml` (the `features` task) and the `beals-instance` and
  `beals-files` manifests. It starts when no other session is editing those.
- The interface builds on all three OSes. CI runs the tests on Windows, Linux and macOS, as for the
  other crates.

## Testing

Per CLAUDE.md: tests that use the real desktop are `live_*` and `#[ignore]`. They only read, or act
on things the test created. A test that changes anything else also needs an opt-in variable, which
agents never set.

- **Plain unit tests (every OS):**
  - `listed` and its cases (ported from alt-tab's `model.rs` tests)
  - the lock poll and resume rechecks (ported from PCPanel-rs)
  - the WinEvent and window-message translation to `WindowEvent` and `SessionEvent`, as pure
    functions
  - `Hold` releasing on drop and on the limit
  - every neutral call returns `Unsupported` on Linux and macOS
- **Windows, not live (own windows only):**
  - The session window: send `WM_QUERYENDSESSION`, `WM_ENDSESSION`, `WM_POWERBROADCAST` and
    `WM_WTSSESSION_CHANGE` to the test's own window (PCPanel-rs's `logoff_cancels_the_token` test).
    Check the events and that `Ending` waits for the hold and no longer than the limit.
  - The user tests ported from beals-instance (`whoami` comparison).
  - `Process` on the test's own process (path, start time); `end_if_same` on a child the test spawned.
  - A hidden window the test made is not in `app_windows()` (alt-tab's test).
- **Windows, live, read-only:**
  - `live_focus_hook_starts_and_stops`: the hook installs and the watch drops cleanly.
  - `live_app_windows_lists_something`, `live_processes_finds_this_process`.
  - `live_priority_raises_this_process`: changes only the test process.
- **Windows, live, opt-in** (`BEALS_LIVE_FOCUS=1`, never set by agents):
  `live_focus_follows_a_window_the_test_shows`. It creates a window, brings it to the front and
  expects a `Focused` event naming the test process. It takes focus, so a person runs it.
- **Compile:** each feature builds alone (`mise run features` gains `beals-platform`), and on every OS.

## Done when

- The crate builds on all three OSes, and its tests pass on Windows, Linux and macOS in CI.
- Each feature builds alone.
- beals-instance and beals-files use `beals-platform` for the SID and elevation, with no copy left, and
  their tests still pass.
- Given the same window or process, the crate returns what each app gets today:
  - lghub-rs: the full path, or the file name for a protected process
  - PCPanel-rs: the file name (`App.name`), with the `AppWindows` focus filter
  - alt-tab: the same `listed` verdicts as its `model.rs` tests
- The README shows each app's switch: lghub-rs's focus and session wiring, PCPanel-rs's lights and
  logoff wait with `beals-daemon`'s `Shutdown`, alt-tab's window-event hook on its own thread.
- `docs/candidates.md` is not edited (it is the research record).

## Known limits

- Only Windows is implemented. The other OSes are checked on paper, and some rows are marked
  unverified.
- The shell hook for flash depends on Explorer; whether it survives an Explorer restart is unchecked.
- `App.id` (AUMID) needs COM; on a caller's thread without COM it is `None`.
- Building against `windows` 0.101 while an app is on 0.62 compiles both.
- A hold can't stop Windows from ending the process after its own timeout.

## Estimate

About 2 days of agent work, review included.

## Left to the builder

Module layout, error types, exact names, how a `Watch` stops its thread, how `WindowId` is stored,
how COM is detected on a caller's thread, which `windows` crate features each feature enables, the
README text.

## Follow-ups (not in this build)

- macOS and Linux backends, in the order the apps need them.
- `beals-daemon`'s `force_stop` uses `beals_platform::Process` (and the Linux and macOS process checks move
  into this crate).
- PCPanel-rs's M2 ("end program" can end Explorer) belongs to its end-program action, which stays in
  the app.
