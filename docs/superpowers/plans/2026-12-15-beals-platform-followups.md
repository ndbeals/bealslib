# beals-platform follow-ups

Found while building and reviewing `crates/beals-platform` (plan: `2026-12-15-beals-platform.md`, spec: `../specs/2026-12-15-beals-platform-design.md`). Check this file before changing the crate.

**The trials on Windows 11 below** can be repeated with `mise run vm test` (`scripts/windows-vm/`).

## Not in this build

- **macOS backends, and other processes and priority on Linux**, in the order the apps need them. The spec's "Other OSes" table is the starting point. Until then those calls return `Unsupported` (`user_id` and `is_elevated` work on Unix).
- **Linux scope (owner, 2026-12-22):** Wayland only: wlroots compositors first, tested on headless `sway`, then KDE. No X11.
  The owner won't build GNOME, but others may add it or another compositor, so the interface must leave room for that.
  - A compositor is one more backend inside this crate: a module, a probe and its place in the order. No public backend
    trait or plugins: a trait would freeze the internals before a second backend has shown what they need.
  - Done (2026-12-23): focus and window lists for wlroots compositors and KDE (`src/platform/wayland/`), tested by
    `mise run test-wayland`: one connection per process, and `#[non_exhaustive]` types. `Choice` keeps a fallback when the
    earlier backends can never work, as for KDE after wlroots.
  - Open: KWin tells the stacking order a moment after the focus. An app that calls `app_windows` as soon as it hears
    of a focus change can get the old order, and no event says when the new one is there. Seen in the live test with
    little CPU (2 of 60 runs).
  - The live tests also pass on KWin 6.8.4 and Sway 1.12 (2026-12-23, an Arch image that isn't in the repo).
  - KWin's rule for who sees its windows changed in 6.8 (read in its source, `src/wayland_server.cpp`): before, a
    `.desktop` file with `X-KDE-Wayland-Interfaces`; since, everyone but Flatpaks and snaps.
  - Done (2026-12-23): on KDE, `on_current_desktop` (`org_kde_plasma_virtual_desktop_management`) and `watch_attention`
    (the state `demands_attention`). A switch of the desktop is an `Appeared` for each window that comes or goes. Not
    tried: a desktop for each screen.
  - Done (2026-12-23): session events from logind (`src/platform/logind.rs`), tested by `mise run test-wayland`
    against python-dbusmock's logind. `Locked` follows `LockedHint` only: `Lock` and `Unlock` are requests, and with
    swaylock an unlock would never have followed. The callback runs outside `zbus::block_on`, which one runtime
    serves for the whole process if any crate turns on zbus's `tokio` feature.
    - Tried (2026-12-23): systemd 257's logind in an emulated PC, with a real suspend (S3) and power-off that waited for
      their holds, the app as a service of the user; KDE 6.8's real lock screen against the mock; all these tests with
      zbus's `tokio` on. The first delay lock makes logind start polkit, so `watch_session` doesn't wait for it.
    - swaylock, swayidle, hyprlock and hypridle never set `LockedHint` (read in their sources).
    - Not tried: a PC that sleeps for real, elogind.
    - Could come later: locks on sway (Hyprland alone has a protocol that tells of them), `DisplayOn` from
      `wlr-output-power-management`, a log-off.
  - Done (2026-12-23): `idle_time` from `ext_idle_notifier_v1` (`wayland/idle.rs`), on the connection of the windows. One
    notification of 1 s runs for as long as the connection does.
    - `session` now turns on `windows-list`, so that the Wayland module has one shape.
    - Tried (2026-12-23): an idle inhibitor. Sway 1.10 (version 1) then stays at zero, Sway 1.12 (version 2) counts on.
  - Done (2026-12-23): icons from `.desktop` files and the icon theme (`src/platform/linux_icons.rs`), drawn by `resvg`
    without its fonts.
    - Left out: `.desktop` files in subfolders of `applications`, XPM, `~/.icons`, `Exec=env …`, and the icon a KDE
      window itself has (`get_icon` gives Qt's own format).
    - Not tried: a real desktop with a theme of the user's choice.
  - Not tried: other wlroots compositors than sway, several seats, a real desktop, or a real Flatpak or snap.
    `test-wayland` isn't in CI.
- **Process checks on Linux and macOS**: `beals-daemon`'s `force_stop` uses `beals_platform::Process` on Windows; its Linux and macOS `Proof` should move into this crate.
- **PCPanel-rs "end program" can end Explorer (M2)**: belongs to the app's end-program action, which stays in the app.
- **Of the apps, only tavo uses the crate (tag `v0.1.9`)**: switching lghub-rs, PCPanel-rs and alt-tab is a separate request (the README shows each).
- **Tried with a real Explorer restart** (2026-12-23, Windows 11): the flash watch and the focus watch both went on, in an elevated app too. The test in the repo still covers only the handling of Explorer's `TaskbarCreated` message.
- **Not compiled or run here**: the crate on Linux and macOS (CI covers both).
- **The hidden window ran on Windows only in CI (2026-12-24, pull request 10)**: `platform/windows/hidden.rs`, and the session and flash watches on top of it. Lint and all tests that don't need opt-in passed there. The `live_*` tests and restarts of Explorer passed with it on Windows 11 on 2026-12-24 (`mise run vm test live explorer`). No app has run with it.

- **Thread priorities** (`docs/research/windows-thread-priorities.md`, 2026-12-23): not run yet are the keyboard hook, elevated
  runs and REALTIME. A person starts them (commands in the report). Then fill in verdicts 7 and 8, and what alt-tab should use. `SendInput` calls are left out on purpose (see the report). Not looked
  into: the rare waits of up to seconds for a posted message, which no priority prevents.

## Rulings and shortcuts

- `WindowId` wraps a `u64`. The focus watch does not skip this process's own windows (lghub-rs today); the window events do (alt-tab).
- `make_thread_urgent` takes no name. The focus watch's own call drops the `Report` (a `Watch` has nowhere to carry it).
- `raise_process` also raises the calling thread (as lghub-rs did): call it once, on the main thread.
- A kind's first backend is kept once it has worked; after a fallback or a failure the next watch probes again (`backends()` gives the latest choice). A later start failure of the chosen backend reports `Unsupported`, with no second fallback.
- A foreground change to no window reaches the focus callback as `None` (`All`); `WindowEventHook::install` drops it.
- The focus watch's threads have COM (multithreaded), so `Focused.app.id` is read there. The first read after COM starts is slow, so the hook thread does one as it starts. Other reads of app ids and desktops need a thread that initialised COM itself; one that only shares another thread's multithreaded apartment gets `None`.
- `beals-instance`'s `platform/windows.rs` is now a test-only helper and its `windows` dependency a dev-dependency.
- The `session` and `flash` stop is a private message to the watch's own window, not a thread `WM_QUIT`, and not `WM_CLOSE`, which other programs post. A message loop in the app's callback can lose either kind, so every watch also has a flag (`msgloop::Stop`), read after each call.
- The hidden window (`platform/windows/hidden.rs`) owns what the session and flash watches share: the window and its thread's state, that stop, a callback that panics, and a message that arrives while the callback runs. A watch supplies what it registers the window for and what a message means (`Messages`); a message that can't wait for the callback (`TaskbarCreated`) goes to `Messages::always`.

## Icons (2026-12-23)

- From alt-tab's `icons.rs`. alt-tab and PCPanel-rs (`pcpanel-overlay/src/win32.rs` `exe_icon`) still have their own.
- `app_icon` gives at most 48 pixels, the largest the shell has without a tile. The app's package has images up to
  256 pixels (`altform-unplated`); not used.
- It gives them without the tile, which looked like a border in alt-tab. White ones (Settings) vanish on a light
  background.
- Tried on Windows 11 (2026-12-23) with 12 apps. Pictures and transparency are right, and Settings is no longer white. Asked for
  48 or more, the shell gave 7 of them at most a 44 pixel bitmap, so the icon is 28 to 34 pixels (Settings, Store, Notepad,
  Paint, Outlook, Media Player and others). Larger ones would have to come from the app's package.

## Review minors, still open

- **Messages and loops**
  - The flash watch's stop (`4d3f94a`) has a test, on a window that isn't registered with the shell, so it needs no Explorer; the stop, a panicking callback and a drop from inside the callback are tested once, on a plain hidden window.
  - A storm of window events can hold off the stop of a focus or window watch while it lasts: Windows hands hook events over before the `WM_QUIT`. With 1,000 events a second from each of 3 threads a drop took 2 to 10 ms; with about 5,000 in total it hadn't ended after 5 s (both in a test program). Removing the hook at the first skipped event might help; not tried.
  - `Stop` is read after the calls this crate makes. If an app's callback creates a window on the watch's thread and that window's procedure runs a loop that drops the `WM_QUIT`, the drop still hangs (seen in a test program). A second check in `pump_messages`, after `DispatchMessageW`, would cover it.
  - New with `4d3f94a`: when a watch is dropped during its callback, a second `WM_QUIT` can still be waiting while the app's callback is dropped. A dialog or message loop that the app runs in that `Drop` ends at once. Found by reading.
  - `quit()` relies on the `JoinHandle` being alive, which keeps the thread id reserved.
  - `GetMessageW` returning -1 ends the loop silently.
  - A message that arrives while the session or flash callback pumps messages gets default handling (a nested `WM_ENDSESSION` would get no hold). Callbacks must return quickly. Tested on a plain hidden window.
  - A callback on the app's own thread (`WindowEventHook`) that panics posts `WM_QUIT` to that thread: the app's loop ends. Kept, and said in the README.
  - While every call of a window event callback lets in another event, `Delivery::deliver` (`hook.rs`) doesn't return to the message loop.
- **Registration and lists**
  - Two copies of this crate in one process collide on the window class name: the second copy's watch fails with an error.
- **Code and tests**
  - `Watch` holds one `JoinHandle`: a watch whose callback thread differs from its window thread must not be dropped on the callback thread.
  - The poll backend is only chosen when the hook probe fails, so it is tested directly, not through `watch_focus`.
  - `beals_platform::platform::windows` is re-exported at the crate root.

## windows 0.101 differences

The plan was written against windows 0.62. Names that differ, or needed a new Cargo feature:

- `RegisterClassW` and `WNDCLASSW` need `Win32_Graphics_Gdi`.
- `HSHELL_FLASH` is not defined: written as `HSHELL_REDRAW | HSHELL_HIGHBIT`.
- `SetWinEventHook` takes `Option<HMODULE>`; `CreateWindowExW` returns `Result<HWND>` and takes `Option` for parent, menu, instance and param; `GetWindow` returns `Result<HWND>`; `PostMessageW`, `SendMessageW`, `SetTimer`, `KillTimer` and `IsWindow` take `Option` arguments; `PeekMessageW` and `GetMessageW` take `Option<HWND>`.
- `IsWindowVisible` and `IsIconic` return `windows::core::BOOL`; `CoInitializeEx` returns `HRESULT` (`.ok()`); `PostThreadMessageW` returns `Result<()>`; `GetPriorityClass` returns `u32`.
- `IPropertyStore::GetValue` needs `Win32_System_Com_StructuredStorage` and `Win32_System_Variant`.
- `Owned<HWINEVENTHOOK>` works (its `Free` unhooks).
- `app_id` in `list.rs` relies on `windows`' `Drop` for `PROPVARIANT` calling `PropVariantClear`, or
  each AUMID string leaks. The 0.101 release notes say that `Drop` was removed, but the published
  0.101.0 source still has it (checked 2026-12-17). Check it again on every `windows` bump.
- Features added to the crate: `Win32_System_Diagnostics_ToolHelp`, `Win32_System_Memory`, `Wdk_Graphics_Direct3D`, `Win32_Graphics_Dwm`, `Win32_UI_Accessibility`, `Win32_System_Com`, `Win32_UI_Shell`, `Win32_UI_Shell_PropertiesSystem`, `Win32_Storage_EnhancedStorage`, `Win32_System_LibraryLoader`, `Win32_System_Power`, `Win32_System_RemoteDesktop`, `Win32_System_StationsAndDesktops`, `Win32_System_SystemServices`.
- Everything else compiled unchanged (`OpenProcessToken`, `GetTokenInformation`, `ConvertSidToStringSidW`, `LocalFree`, `GetStdHandle`, `AttachConsole`, `OpenProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW`, ToolHelp, the `D3DKMT*` calls).

## `FactsReader` (2026-12-22)

- **Tried with a real Explorer restart** (2026-12-23, Windows 11, twice): the desktop was `None` for about half a second, then
  right again. The calls failed with `0x80040154` (class not registered) and `0x80004001` (not implemented), which
  `server_gone` doesn't list, and the same object then worked again. So it needs no new code there.
- Which errors mean "the server is gone" (`kept::server_gone`) comes from the codes' names and Microsoft's
  text for `RPC_E_DISCONNECTED`. None of them was seen in those restarts. Windows 10 wasn't tried.
- alt-tab also reads each window's desktop ID (`GetWindowDesktopId`), which `Facts` doesn't have, so it still
  needs an object of its own for that.

## Switching windows, monitors, input, starting without admin rights (2026-12-24)

Checked on Windows 11 with `mise run vm test activate typing unelevated monitors`. By hand: another administrator's account, a locked PC, and an
elevated window in front.

- **Not on Linux:** wlroots' and KDE's protocols can both bring a window to the front and close it. No app asked for it yet.
- **Not tried:** several monitors, a scale other than 100 %, Windows 10, and whether a program from `start_unelevated` can bring its own window
  to the front after `AllowSetForegroundWindow`.
- **The tap's inner key matters:** with Alt alone, the check hung in the menu of the window in front.
- **A minimized window comes to the front without the tap:** restoring it is enough on Windows 11. A covered one doesn't.
- **`start_unelevated` looks like parent process spoofing** to security software, as every way to do this does. None was tried.
- Input that the app sends has no mark (`dwExtraInfo`). alt-tab's own hook tells its mask key by one, so that key stays in alt-tab.
