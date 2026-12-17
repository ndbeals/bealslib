# beals-platform follow-ups

Found while building and reviewing `crates/beals-platform` (plan: `2026-12-15-beals-platform.md`, spec: `../specs/2026-12-15-beals-platform-design.md`). Check this file before changing the crate.

## Not in this build

- **macOS and Linux backends**, in the order the apps need them. The spec's "Other OSes" table is the starting point. Until then every neutral call off Windows returns `Unsupported` (`user_id` and `is_elevated` work on Unix).
- **Process checks on Linux and macOS**: `beals-daemon`'s `force_stop` uses `beals_platform::Process` on Windows; its Linux and macOS `Proof` should move into this crate.
- **PCPanel-rs "end program" can end Explorer (M2)**: belongs to the app's end-program action, which stays in the app.
- **No app uses the crate yet**: switching lghub-rs, PCPanel-rs and alt-tab is a separate request (the README shows each).
- **Unchecked: does the flash shell hook survive an Explorer restart?** `windows::watch_flash` registers once and is not re-registered.
- **Not compiled or run here**: the crate on Linux and macOS (CI covers both), and `live_focus_follows_a_window_the_test_shows` (needs `BEALS_LIVE_FOCUS=1`; agents never set it).

## Rulings and shortcuts

- `WindowId` wraps a `u64`. The focus watch does not skip this process's own windows (lghub-rs today); the window events do (alt-tab).
- `make_thread_urgent` takes no name. The focus watch's own call drops the `Report` (a `Watch` has nowhere to carry it).
- `raise_process` also raises the calling thread (as lghub-rs did): call it once, on the main thread.
- A kind's first backend is kept once it has worked; after a fallback or a failure the next watch probes again (`backends()` gives the latest choice). A later start failure of the chosen backend reports `Unsupported`, with no second fallback.
- A foreground change to no window reaches the focus callback as `None` (`All`); `WindowEventHook::install` drops it.
- The focus watch's threads have COM (multithreaded), so `Focused.app.id` is read there. The first read after COM starts is slow, so the hook thread does one as it starts. Other reads of app ids and desktops need a thread that initialised COM itself; one that only shares another thread's multithreaded apartment gets `None`.
- `beals-instance`'s `platform/windows.rs` is now a test-only helper and its `windows` dependency a dev-dependency.
- The `session` and `flash` stop is a private message to the watch's own window (survives modal loops), not a thread `WM_QUIT`, and not `WM_CLOSE`, which other programs post.

## Review minors, still open

- **Messages and loops**
  - A `WM_QUIT` from `PostThreadMessageW` is lost in a modal loop (the session and flash watches post a message to their window instead). `quit()` relies on the `JoinHandle` being alive, which keeps the thread id reserved.
  - `GetMessageW` returning -1 ends the loop silently.
  - A message that arrives while the session or flash callback pumps messages gets default handling (a nested `WM_ENDSESSION` would get no hold). Callbacks must return quickly.
  - A callback on the app's own thread (`WindowEventHook`) that panics posts `WM_QUIT` to that thread: the app's loop ends.
  - While every call of a window event callback lets in another event, `Delivery::deliver` (`hook.rs`) doesn't return to the message loop.
- **Registration and lists**
  - A failed `RegisterClassW` is remembered for the process, so every later watch of that kind fails without an OS error code; two copies of this crate in one process would collide on the class name.
  - `WindowEvent::Gone` may name an id that was never top-level.
- **Code and tests**
  - `Watch` holds one `JoinHandle`: a watch whose callback thread differs from its window thread must not be dropped on the callback thread.
  - The backend name is given twice in the `FOCUS`, `SESSION` and `WINDOWS` statics.
  - The `Watch` drop test doesn't assert the thread ended; the `guarded` test prints the panic text.
  - No unit test for the hook's `on_event` filter; the poll backend is only chosen when the hook probe fails, so it is tested directly, not through `watch_focus`.
  - `user_sid` (re-export in `beals-instance`) shows `user_id`'s docs.
  - `beals_platform::platform::windows` is re-exported at the crate root.
  - The panic paths of the hook watches (`hook.rs`) and the poll watch (`focus.rs`) have no end-to-end test; `Locked(false)` can come twice after a wake (the recheck after the resume's own read, ported from PCPanel-rs).

## windows 0.101 differences

The plan was written against windows 0.62. Names that differ, or needed a new Cargo feature:

- `RegisterClassW` and `WNDCLASSW` need `Win32_Graphics_Gdi`.
- `HSHELL_FLASH` is not defined: written as `HSHELL_REDRAW | HSHELL_HIGHBIT`.
- `SetWinEventHook` takes `Option<HMODULE>`; `CreateWindowExW` returns `Result<HWND>` and takes `Option` for parent, menu, instance and param; `GetWindow` returns `Result<HWND>`; `PostMessageW`, `SendMessageW`, `SetTimer`, `KillTimer` and `IsWindow` take `Option` arguments; `PeekMessageW` and `GetMessageW` take `Option<HWND>`.
- `IsWindowVisible` and `IsIconic` return `windows::core::BOOL`; `CoInitializeEx` returns `HRESULT` (`.ok()`); `PostThreadMessageW` returns `Result<()>`; `GetPriorityClass` returns `u32`.
- `IPropertyStore::GetValue` needs `Win32_System_Com_StructuredStorage` and `Win32_System_Variant`.
- `Owned<HWINEVENTHOOK>` works (its `Free` unhooks).
- Features added to the crate: `Win32_System_Diagnostics_ToolHelp`, `Win32_System_Memory`, `Wdk_Graphics_Direct3D`, `Win32_Graphics_Dwm`, `Win32_UI_Accessibility`, `Win32_System_Com`, `Win32_UI_Shell`, `Win32_UI_Shell_PropertiesSystem`, `Win32_Storage_EnhancedStorage`, `Win32_System_LibraryLoader`, `Win32_System_Power`, `Win32_System_RemoteDesktop`, `Win32_System_StationsAndDesktops`, `Win32_System_SystemServices`.
- Everything else compiled unchanged (`OpenProcessToken`, `GetTokenInformation`, `ConvertSidToStringSidW`, `LocalFree`, `GetStdHandle`, `AttachConsole`, `OpenProcess`, `GetProcessTimes`, `QueryFullProcessImageNameW`, ToolHelp, the `D3DKMT*` calls).
