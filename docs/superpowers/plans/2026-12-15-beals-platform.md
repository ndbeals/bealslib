# beals-platform Implementation Plan

**Status: built and merged.** The boxes below were never ticked; this plan is history, not work to do.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One crate, `crates/beals-platform`, with an OS-neutral interface for focus, window lists, session events, processes, user and priority, implemented on Windows, and the SID and elevation copies in `beals-instance` and `beals-files` replaced by it.

**Architecture:** The neutral types and the backend-choice and hold machinery are plain Rust, tested on every OS. Windows code is ported from lghub-rs (focus, processes, priority, console), PCPanel-rs (session window) and alt-tab (listing rule, window events), each behind a feature. On Linux and macOS the neutral calls return `Unsupported`, except `user_id` and `is_elevated`, which move from `beals-instance`.

**Tech Stack:** Rust (toolchain from `rust-toolchain.toml`), `windows` 0.101 (workspace), `rustix` on Unix; dev: `tempfile`. Tests run with nextest.

**Spec:** `docs/superpowers/specs/2026-12-15-beals-platform-design.md`

**Before starting (gate, not a task):** no other session is editing `Cargo.lock`, `mise.toml` or the `beals-instance` / `beals-files` manifests (beals-ipc and beals-telemetry are also queued). Work in a worktree. Sources are read-only: **lg** = `../lghub-rs/crates/lghub-daemon/src/`, **lgipc** = `../lghub-rs/crates/lghub-ipc/src/`, **pc** = `../PCPanel-rs/crates/pcpanel-daemon/src/`, **at** = `../alt-tab/crates/alt-tab-windows/src/`.

## Global Constraints

- The crate builds on Windows, Linux and macOS; CI runs `mise run test` on all three (existing `.github/workflows/test.yml`, unchanged).
- Features, none on by default: `focus`, `session`, `windows-list`, `processes`, `priority`. Each builds alone. `windows-list` enables `processes`; `focus` enables `windows-list` and `priority`; `session` enables `processes`.
- No `windows`-crate type in any public signature. `beals_platform::windows` exists only under `cfg(windows)`.
- `windows` at the workspace version (0.101). No new dependencies.
- Limits: `SLEEP_HOLD_LIMIT` = 1.5 s, `ENDING_HOLD_LIMIT` = 4.5 s. Focus poll interval 1 s. Lock poll: 3 equal readings, never "locked" before one "unlocked", registration retried every 5 polls (5 s). Resume rechecks: 5. Clock jump: over 10 s.
- `WM_QUERYENDSESSION` always answers "allow".
- No hook shares a thread with code that waits: focus, session, flash and window watches each own a thread.
- Process paths: try a 1024-unit buffer, then 32 768 (fixes PCPanel-rs M7).
- `unsafe_code` is allowed only in `src/platform/windows/*.rs` and `src/platform/unix.rs`, with `#![allow(unsafe_code)]` and a `// SAFETY:` comment on every block.
- Tests using the real desktop are `live_*` and `#[ignore]`; they only read or act on what the test made. `BEALS_LIVE_FOCUS=1` gates the one test that takes focus; agents never set it.
- `beals-instance`'s public `user_sid() -> io::Result<String>` (Windows) and `is_elevated() -> bool` keep their names and signatures.
- Only relative paths in committed files. Commit locally, never push.
- Plan calls not in the spec: `WindowId` wraps a `u64`; focus does **not** skip this process's own windows (lghub-rs today), window events do (alt-tab); `make_thread_urgent` takes no name (the app logs the `Report`); COM on a caller's thread is detected with `CoGetApartmentType`.

## Review Focus

1. A `Hold` the app never drops: the OS is released at the limit, not later (Task 3, Task 8).
2. The app drops its `Watch` from inside its own callback: no deadlock (Drop must not join the current thread) (Task 3).
3. A protected process (pid 4, "System") or one gone since: `App.exe` is `None`, `App.name` comes from the process list, nothing panics (Task 4).
4. A window closed between the event and reading it: the event is still delivered or dropped, never a panic or a bogus `App` (Task 6).
5. A callback that panics: the watch's thread ends, the process lives, dropping the `Watch` still returns (Task 3, used by every watch; Task 8 tests it end to end).

## File structure

```
crates/beals-platform/
  Cargo.toml
  README.md                    each app's switch-over (doc-tested, no_run)
  src/lib.rs                   features, re-exports
  src/types.rs                 App, WindowId, Unsupported, EventKind, Report
  src/user.rs                  user_id, is_elevated (dispatch)
  src/process.rs               Process, ProcessEntry, processes()
  src/backend.rs               Choice cache, backends(), Backends
  src/watch.rs                 Watch, Hold, limits, guarded
  src/focus.rs                 Focused, FocusFilter, watch_focus, focused (feature focus)
  src/session.rs               SessionEvent, watch_session (feature session)
  src/windows_list.rs          WindowEvent, Window, app_windows, watch_windows (feature windows-list)
  src/priority.rs              raise_process, make_thread_urgent (feature priority)
  src/platform/mod.rs
  src/platform/unix.rs         user_id, is_elevated (moved from beals-instance)
  src/platform/unsupported.rs  Err(Unsupported) for every neutral call off Windows
  src/platform/windows/mod.rs      pub mod for beals_platform::windows: hwnd, window_id, re-exports, io_error
  src/platform/windows/user.rs     (beals-instance platform/windows.rs)
  src/platform/windows/process.rs  (lgipc win32.rs Process, lg procs_win.rs entries/name_of)
  src/platform/windows/console.rs  (lg console_win.rs)
  src/platform/windows/priority.rs (lg priority_win.rs + at platform.rs GPU part)
  src/platform/windows/msgloop.rs  thread-with-message-loop helper, ready handshake, WM_QUIT stop
  src/platform/windows/hook.rs     WinEvent hook guard, translation (at list/thread.rs, lg focus_hook_win.rs)
  src/platform/windows/list.rs     Facts, listed, facts(), top_level, cloaked, title, Desktops, app_id (at model.rs, windows.rs)
  src/platform/windows/focus.rs    foreground, filter, poll backend (lg focus_win.rs)
  src/platform/windows/session.rs  hidden window, LockPoll, Recheck, holds (pc system_win.rs, session_win.rs)
  src/platform/windows/flash.rs    shell-hook flash window (pc system_win.rs)
docs/superpowers/plans/2026-12-15-beals-platform-followups.md
```

---

### Task 1: Crate, neutral types, user and console

**Files:**
- Create: `crates/beals-platform/{Cargo.toml,src/lib.rs,src/types.rs,src/user.rs,src/platform/mod.rs,src/platform/unix.rs,src/platform/unsupported.rs,src/platform/windows/{mod.rs,user.rs,console.rs}}`
- Modify: `mise.toml` (`[tasks.features]`)

**Interfaces:**
- Produces:
  - `pub struct App { pub pid: Option<u32>, pub exe: Option<PathBuf>, pub name: String, pub id: Option<String> }` (Clone, Debug, PartialEq, Eq)
  - `pub struct WindowId(u64)` (Clone, Copy, Debug, PartialEq, Eq, Hash); no public constructor off Windows
  - `pub struct Unsupported { pub tried: Vec<(&'static str, String)> }` with `Display` ("no backend: <name>: <why>; …", or "not supported on this OS" when empty) and `std::error::Error`
  - `pub enum EventKind { Focus, Lock, Sleep, Display, Ending, Flash, WindowChanges }` (Copy, Debug, PartialEq, Eq)
  - `pub struct Report { pub warnings: Vec<String>, pub notes: Vec<String> }` (Default, Debug)
  - `pub fn user_id() -> io::Result<String>`: Windows SID (cached in a `OnceLock`), Unix effective uid in decimal
  - `pub fn is_elevated() -> io::Result<bool>`: Windows `TokenElevation`, Unix `geteuid().is_root()` (always `Ok`)
  - `beals_platform::windows::{hwnd(WindowId) -> isize, window_id(isize) -> WindowId, attach_parent_console()}`
  - `pub(crate) fn io_error(windows::core::Error) -> io::Error` in `platform/windows/mod.rs` (copied from beals-instance)

- [ ] **Step 1: Write the failing tests**

In `src/user.rs` (all OSes):
```rust
#[test] fn user_id_is_stable() { assert_eq!(user_id().unwrap(), user_id().unwrap()); }
#[test] fn is_elevated_answers() { is_elevated().unwrap(); }
#[cfg(unix)] #[test] fn user_id_is_the_effective_uid() {
    assert_eq!(user_id().unwrap(), rustix::process::geteuid().as_raw().to_string());
}
```
In `src/platform/windows/user.rs`: `user_id_matches_whoami` (moved from beals-files `platform/windows.rs:290`: starts with `S-1-`, no backslash, appears quoted in `whoami /user /fo csv /nh`).
In `src/platform/windows/mod.rs`: `hwnd_round_trips`: `assert_eq!(hwnd(window_id(-2)), -2); assert_eq!(hwnd(window_id(0x7fff_1234)), 0x7fff_1234);`
In `src/types.rs`: `unsupported_names_each_backend`: `Unsupported { tried: vec![("wlr", "no global".into())] }.to_string()` contains `"wlr"` and `"no global"`; empty `tried` displays `"not supported on this OS"`.

- [ ] **Step 2: Run them, expect a build failure**

Run: `mise exec -- cargo nextest run -p beals-platform` — Expected: FAIL (crate missing).

- [ ] **Step 3: Implement**

- `Cargo.toml`: `publish = false`, workspace package fields, `[lints] workspace = true`, the five features with the dependency rules in Global Constraints. `[target.'cfg(windows)'.dependencies] windows` with the always-on features (Foundation, Security, Security_Authorization, System_Threading, System_Console); each feature adds its own `windows/…` features. `[target.'cfg(unix)'.dependencies] rustix` (`process`).
- Windows user code: move `user_sid`/`current_user_sid`/`is_elevated`/`OwnedHandle` from `crates/beals-instance/src/platform/windows.rs`; `is_elevated` now returns the error from `OpenProcessToken`/`GetTokenInformation` instead of `false`.
- `console.rs`: lg `console_win.rs` unchanged.
- `window_id(raw: isize) -> WindowId` stores `raw as u64`; `hwnd` casts back.

- [ ] **Step 4: Add the features check**

Append to `[tasks.features]` in `mise.toml`:
```
"cargo check -p beals-platform --no-default-features --all-targets",
"cargo check -p beals-platform --no-default-features --features focus --all-targets",
"cargo check -p beals-platform --no-default-features --features session --all-targets",
"cargo check -p beals-platform --no-default-features --features windows-list --all-targets",
"cargo check -p beals-platform --no-default-features --features processes --all-targets",
"cargo check -p beals-platform --no-default-features --features priority --all-targets",
"cargo check -p beals-platform --lib",
```

- [ ] **Step 5: Run the tests**

Run: `mise exec -- cargo nextest run -p beals-platform` — Expected: PASS. Then `mise exec -- cargo check -p beals-platform --no-default-features --all-targets` — Expected: no errors.

- [ ] **Step 6: Commit** — `feat(beals-platform): crate, neutral types, user id and elevation, console attach`

---

### Task 2: beals-instance and beals-files use beals-platform

**Files:**
- Modify: `crates/beals-instance/{Cargo.toml,src/lib.rs,src/platform/windows.rs,src/platform/unix.rs}`
- Modify: `crates/beals-files/{Cargo.toml,src/platform/windows.rs}`
- Modify: `docs/superpowers/plans/2026-12-15-beals-instance-daemon-followups.md:9`

**Interfaces:**
- Consumes: `beals_platform::{user_id, is_elevated}` (Task 1)
- Produces (unchanged for callers): `beals_instance::user_sid() -> io::Result<String>` (Windows), `beals_instance::is_elevated() -> bool` (all OSes)

- [ ] **Step 1: Wire the dependency**

`beals-platform = { path = "../beals-platform" }` in `beals-instance` (all targets) and in `beals-files` under `[target.'cfg(windows)'.dependencies]`.

- [ ] **Step 2: Replace the copies**

- `beals-instance/src/lib.rs`: `#[cfg(windows)] pub use beals_platform::user_id as user_sid;` and `pub fn is_elevated() -> bool { beals_platform::is_elevated().unwrap_or(false) }` (doc: a failed check counts as not elevated). Delete `user_sid`, `current_user_sid`, `is_elevated` (and `OwnedHandle` if `dacl_of` no longer needs it) from `platform/windows.rs`; delete `is_elevated` from `platform/unix.rs`. `dacl_of` and `io_error` stay.
- `beals-files/src/platform/windows.rs`: `private_sddl` calls `beals_platform::user_id()`; delete `user_sid`, `current_user_sid`, `OwnedHandle` if unused, and the `user_sid_matches_whoami` test (now in beals-platform).
- Follow-ups line 9 becomes: `- ~~**beals-files uses beals-instance's user SID**~~ Done: both use `beals-platform` (candidate #8).`

- [ ] **Step 3: Run the affected tests**

Run: `mise exec -- cargo nextest run -p beals-instance -p beals-files -p beals-daemon --all-features` — Expected: PASS, including beals-instance's lock-file DACL test and `home.rs`'s endpoint-name test.

- [ ] **Step 4: Check no copy is left**

Run: `git grep -n "ConvertSidToStringSidW\|TokenElevation" -- crates` — Expected: hits only under `crates/beals-platform/`.

- [ ] **Step 5: Commit** — `refactor: beals-instance and beals-files take the SID and elevation from beals-platform`

---

### Task 3: Backend choice, Watch and Hold

**Files:**
- Create: `crates/beals-platform/src/{backend.rs,watch.rs}`, `src/platform/windows/msgloop.rs`

**Interfaces:**
- Produces:
  - `pub struct Watch`: `pub fn backend(&self) -> &'static str`, `pub fn missing(&self) -> &[EventKind]`; `Drop` stops the thread and joins it, except when dropped on that thread (then it only asks it to stop)
  - `pub(crate) fn Watch::new(backend: &'static str, missing: Vec<EventKind>, stop: Box<dyn FnOnce() + Send>, thread: JoinHandle<()>) -> Watch`
  - `pub struct Hold` (not Clone): released on drop; `pub(crate) fn Hold::new() -> (Hold, Release)`; `pub(crate) fn Release::wait(&self, limit: Duration) -> bool` (true = released in time)
  - `pub const SLEEP_HOLD_LIMIT: Duration = Duration::from_millis(1500);` `pub const ENDING_HOLD_LIMIT: Duration = Duration::from_millis(4500);`
  - `pub(crate) struct Choice<B: Copy>(OnceLock<Result<B, Unsupported>>)` with `fn get_or_probe(&self, probes: &[(&'static str, &dyn Fn() -> Result<B, String>)]) -> Result<B, Unsupported>`: the first call runs the probes in order and stores the first `Ok` (or `Unsupported` with every `(name, why)`); later calls return the stored value without probing
  - `pub fn backends() -> Backends`; `pub struct Backends { pub focus: Option<Result<&'static str, Unsupported>>, pub session: …, pub windows: … }` (`None` = not used yet)
  - `pub(crate) fn guarded<T>(f: impl FnOnce() -> T) -> Option<T>`: `catch_unwind(AssertUnwindSafe(f)).ok()`; every callback into app code goes through it, and `None` ends the watch's thread
  - Windows: `pub(crate) fn spawn_loop(name: &str, setup: impl FnOnce() -> io::Result<()> + Send + 'static) -> io::Result<(u32 /*thread id*/, JoinHandle<()>)>`: spawns, runs `setup` on the thread, sends its result back (ready handshake, as lg `focus_hook_win.rs:30-58`), then pumps `GetMessageW` until `WM_QUIT`; stop = `PostThreadMessageW(id, WM_QUIT)`

- [ ] **Step 1: Write the failing tests** (all OSes, in `watch.rs` and `backend.rs`)

```rust
#[test] fn a_hold_released_early_returns_true() { let (h, r) = Hold::new(); drop(h); assert!(r.wait(Duration::from_secs(5))); }
#[test] fn a_hold_never_dropped_times_out_at_the_limit() {
    let (h, r) = Hold::new(); let t = Instant::now();
    assert!(!r.wait(Duration::from_millis(200)));
    assert!(t.elapsed() >= Duration::from_millis(200) && t.elapsed() < Duration::from_millis(600)); drop(h);
}
#[test] fn a_hold_sent_to_another_thread_releases_from_there() { /* move h into a thread that sleeps 100 ms then drops; wait(5 s) is true and takes >= 100 ms */ }
#[test] fn the_choice_probes_once() { /* a counter in the probe; two get_or_probe calls; counter == 1 */ }
#[test] fn the_choice_takes_the_first_working_backend() { /* probes [("a", Err), ("b", Ok(2)), ("c", Ok(3))] -> Ok(2); "c" never runs */ }
#[test] fn no_working_backend_names_each_one() { /* all Err -> Unsupported.tried == [("a", why_a), ("b", why_b)] */ }
#[test] fn a_watch_dropped_on_its_own_thread_does_not_deadlock() { /* the thread owns its Watch and drops it; the test thread joins within 2 s */ }
#[test] fn guarded_catches_a_panic() { assert_eq!(guarded(|| -> u8 { panic!("x") }), None); assert_eq!(guarded(|| 1), Some(1)); }
```
Windows, in `msgloop.rs`: `a_loop_starts_and_stops` (spawn_loop with an `Ok` setup, post WM_QUIT, join within 2 s) and `a_failed_setup_is_returned` (setup returns `Err(io::Error::other("x"))` → `spawn_loop` returns that error).

- [ ] **Step 2: Run them, expect FAIL** — `mise exec -- cargo nextest run -p beals-platform`
- [ ] **Step 3: Implement** — `Hold` is an `Arc<(Mutex<bool>, Condvar)>`; `Watch` compares `thread::current().id()` with its thread's id before joining.
- [ ] **Step 4: Run them, expect PASS** — same command.
- [ ] **Step 5: Commit** — `feat(beals-platform): backend choice, Watch and Hold`

---

### Task 4: Processes (feature `processes`)

**Files:**
- Create: `crates/beals-platform/src/process.rs`, `src/platform/windows/process.rs`
- Modify: `src/platform/unsupported.rs`

**Interfaces:**
- Produces:
  - `pub struct ProcessEntry { pub pid: u32, pub name: String }`
  - `#[cfg(feature = "processes")] pub fn processes() -> Result<Vec<ProcessEntry>, Unsupported>` (ToolHelp, lg `procs_win.rs` `entries`)
  - `pub struct Process` (always on): `open(pid: u32) -> io::Result<Process>` (query + terminate rights, falling back to query-only on access denied), `exe(&self) -> io::Result<PathBuf>`, `started(&self) -> io::Result<SystemTime>`, `end_if_same(&self, exe: &Path) -> io::Result<bool>` (re-reads the path through this handle, compares case-insensitively on Windows, terminates with exit code 1 only on a match). Off Windows every method returns `io::ErrorKind::Unsupported`.
  - `pub(crate) fn app_of_pid(pid: u32) -> App` (Windows, feature `processes`): `exe` from `Process::open(pid)?.exe()`, else `None`; `name` = file name of `exe`, else the ToolHelp name, else `pid.to_string()`; `id: None`

- [ ] **Step 1: Write the failing tests** (Windows)

```rust
#[test] fn opens_its_own_process() { let p = Process::open(std::process::id()).unwrap();
    assert_eq!(p.exe().unwrap(), std::env::current_exe().unwrap());
    let s = p.started().unwrap(); assert!(s <= SystemTime::now() && s > SystemTime::now() - Duration::from_secs(24*3600)); }
#[test] fn end_if_same_refuses_another_exe() { /* spawn a child "ping -n 30 127.0.0.1" with stdout null; open it;
    end_if_same(Path::new("not-ping.exe")) == Ok(false) and the child still runs;
    end_if_same(&p.exe()?) == Ok(true) and child.wait() returns within 5 s */ }
#[test] #[ignore] fn live_processes_finds_this_process() { /* reads only: processes() contains std::process::id() with this exe's file name */ }
#[test] fn a_protected_process_is_named_from_the_list() { let a = app_of_pid(4); assert_eq!(a.exe, None); assert_eq!(a.name, "System"); assert_eq!(a.pid, Some(4)); }
#[test] fn this_process_gives_its_full_path_and_file_name() { let a = app_of_pid(std::process::id());
    assert_eq!(a.exe.as_deref(), Some(std::env::current_exe().unwrap().as_path()));
    assert_eq!(a.name, std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy()); }
#[test] fn a_pid_that_does_not_exist_gives_no_path() { /* app_of_pid(u32::MAX - 3): exe None, no panic */ }
```
Off Windows: `processes_is_unsupported` (`processes().is_err()`), `process_open_is_unsupported` (`Process::open(1).unwrap_err().kind() == io::ErrorKind::Unsupported`).

- [ ] **Step 2: Run, expect FAIL** — `mise exec -- cargo nextest run -p beals-platform --features processes`
- [ ] **Step 3: Implement** — port lgipc `win32.rs` `Process` and lg `procs_win.rs` `entries`/`name_of`; path buffer 1024 then 32 768 (at `windows.rs` `path`).
- [ ] **Step 4: Run, expect PASS** — same command; also `--run-ignored only -E 'test(live_processes)'`.
- [ ] **Step 5: Commit** — `feat(beals-platform): processes and Process`

---

### Task 5: Priority (feature `priority`)

**Files:**
- Create: `crates/beals-platform/src/priority.rs`, `src/platform/windows/priority.rs`

**Interfaces:**
- Produces: `pub fn raise_process(min_memory: usize) -> Report`, `pub fn make_thread_urgent() -> Report`, `beals_platform::windows::raise_gpu_priority() -> Report`. Off Windows both neutral calls return `Report { warnings: vec!["not supported on this OS".into()], notes: vec![] }`.

- [ ] **Step 1: Write the failing tests**
  - `live_priority_raises_this_process` (`#[ignore]`, Windows; changes only the test process): `raise_process(16 << 20)` then `GetPriorityClass(GetCurrentProcess()) == HIGH_PRIORITY_CLASS`.
  - `an_urgent_thread_reports_what_it_got` (Windows, on a spawned thread): `make_thread_urgent()` has a note naming MMCSS, or a warning naming TIME_CRITICAL.
  - `priority_is_unsupported_here` (off Windows): the warning above.
- [ ] **Step 2: Run, expect FAIL** — `mise exec -- cargo nextest run -p beals-platform --features priority`
- [ ] **Step 3: Implement** — port lg `priority_win.rs` (`raise_process` with `min_memory` replacing `LOCKED_MEMORY`; max = 4 × `min_memory`); each `warn!` becomes a `Report.warnings` entry, each `debug!` a note. GPU part from at `platform.rs` 175-196 (set, then read back into a note).
- [ ] **Step 4: Run, expect PASS** — same command, plus `--run-ignored only -E 'test(live_priority)'`.
- [ ] **Step 5: Commit** — `feat(beals-platform): process and thread priority`

---

### Task 6: Window list and window events (feature `windows-list`)

**Files:**
- Create: `crates/beals-platform/src/windows_list.rs`, `src/platform/windows/{hook.rs,list.rs}`

**Interfaces:**
- Consumes: `spawn_loop`, `Watch`, `Choice`, `guarded` (Task 3); `app_of_pid`, `Process` (Task 4)
- Produces:
  - `pub enum WindowEvent { Focused(WindowId), Appeared(WindowId), Gone(WindowId), TitleChanged(WindowId), DetailsChanged(WindowId) }`
  - `pub struct Window { pub id: WindowId, pub app: App, pub title: String, pub minimized: bool, pub on_current_desktop: Option<bool>, pub started: Option<SystemTime> }`
  - `pub fn app_windows() -> Result<Vec<Window>, Unsupported>` (z-order, `listed` only)
  - `pub fn watch_windows(on: impl FnMut(WindowEvent) + Send + 'static) -> Result<Watch, Unsupported>` (backend `"winevent"`, thread `beals-windows`, COM STA on it)
  - `beals_platform::windows::{Facts, listed(&Facts) -> bool, facts(WindowId) -> Facts, WindowEventHook}`; `Facts` fields as at `model.rs` 14-26 (`own_process` computed against this process)
  - `WindowEventHook::install(on: impl FnMut(WindowEvent) + 'static) -> io::Result<WindowEventHook>`: on the calling thread, which must pump messages; not `Send`; drop unhooks
  - `pub(crate) fn install_hook(ranges: &[(u32, u32)], skip_own: bool, on: Box<dyn FnMut(u32 /*event*/, WindowId)>) -> io::Result<Vec<Owned<HWINEVENTHOOK>>>` (Task 7 uses it with the foreground range only)
  - `pub(crate) fn translate(event: u32) -> Option<fn(WindowId) -> WindowEvent>`: FOREGROUND→Focused; DESTROY, HIDE→Gone; CREATE, SHOW, CLOAKED, UNCLOAKED→Appeared; NAMECHANGE→TitleChanged; MINIMIZESTART, MINIMIZEEND, MOVESIZEEND→DetailsChanged
  - `pub(crate) fn root_owner(WindowId) -> WindowId` (`GetAncestor(GA_ROOTOWNER)`)
  - `pub(crate) fn app_of_window(WindowId) -> Option<App>` (`None` when the window has no pid any more)

- [ ] **Step 1: Write the failing tests**
  - Port at `list/model.rs` tests `listed_follows_the_basic_rules`, `cloaked_windows_count_only_on_another_desktop`, `our_own_windows_are_never_listed` unchanged (pure).
  - `each_window_event_translates`: one assertion per row of the `translate` mapping above, and `translate(EVENT_SYSTEM_CAPTURESTART)` is `None`.
  - `our_hidden_window_is_not_listed` (port of at `list/thread.rs` test; creates and destroys its own `STATIC` window).
  - `a_closed_window_reads_as_unlisted`: create a window, destroy it, then `facts(id).visible == false`, `listed` is false, and `app_of_window(id)` is `None`.
  - `live_app_windows_lists_something` (`#[ignore]`, read-only): `app_windows()` is `Ok`; every entry has `app.pid.is_some()`; prints counts only, never titles.
  - `live_window_hook_installs_and_unhooks` (`#[ignore]`): `watch_windows(|_| {})` is `Ok` with `backend() == "winevent"`; dropping it returns within 2 s.
  - Off Windows: `app_windows().is_err()`, `watch_windows(|_| {}).is_err()`.
- [ ] **Step 2: Run, expect FAIL** — `mise exec -- cargo nextest run -p beals-platform --features windows-list`
- [ ] **Step 3: Implement** — the hook callback follows at `list/thread.rs` `on_event`: drop non-`OBJID_WINDOW`, non-`CHILDID_SELF` and null; drop non-top-level except DESTROY; flags `WINEVENT_OUTOFCONTEXT` (+ `WINEVENT_SKIPOWNPROCESS` when `skip_own`). The callback goes through `guarded`; a panic posts `WM_QUIT`. `app_windows` reads virtual desktop and AUMID only when `CoGetApartmentType` succeeds, else `None`.
- [ ] **Step 4: Run, expect PASS** — same command, plus the two `live_` tests.
- [ ] **Step 5: Commit** — `feat(beals-platform): window list and window events`

---

### Task 7: Focus (feature `focus`)

**Files:**
- Create: `crates/beals-platform/src/focus.rs`, `src/platform/windows/focus.rs`

**Interfaces:**
- Consumes: `install_hook`, `root_owner`, `facts`, `listed`, `app_of_window` (Task 6); `make_thread_urgent` (Task 5); `Choice`, `spawn_loop`, `Watch`, `guarded` (Task 3)
- Produces:
  - `pub struct Focused { pub window: Option<WindowId>, pub app: Option<App> }`
  - `pub enum FocusFilter { All, AppWindows }`
  - `pub fn focused() -> Result<Option<Focused>, Unsupported>` (`GetForegroundWindow`; `None` for a null window)
  - `pub fn watch_focus(filter: FocusFilter, on: impl FnMut(Option<Focused>) + Send + 'static) -> Result<Watch, Unsupported>`; backends probed once per process: `"winevent"` (thread `beals-focus`, `make_thread_urgent` on it, foreground range only, own process **not** skipped), then `"poll"` (1 s, sends only changes)
  - `pub(crate) fn apply_filter(filter: FocusFilter, window: WindowId, listed_now: impl Fn(WindowId) -> bool, root: impl Fn(WindowId) -> WindowId) -> Option<WindowId>`: `All` → `Some(window)`; `AppWindows` → the window if listed, else its root owner if listed, else `None` (event dropped)

- [ ] **Step 1: Write the failing tests**
  - `all_passes_every_window`, `app_windows_keeps_a_listed_window`, `app_windows_moves_a_dialog_to_its_owner`, `app_windows_drops_the_taskbar`: pure tests of `apply_filter` with closures over a small table of ids.
  - `focused_answers` (Windows; reads which window is in front, changes nothing): `focused()` is `Ok`.
  - `live_focus_hook_starts_and_stops` (`#[ignore]`): `watch_focus(FocusFilter::All, |_| {})` → `backend() == "winevent"`; `backends().focus` is `Some(Ok("winevent"))`; drop returns within 2 s.
  - `live_focus_follows_a_window_the_test_shows` (`#[ignore]`; returns early unless `BEALS_LIVE_FOCUS=1`): creates its own visible titled window, calls `SetForegroundWindow` on it, expects within 5 s a `Focused` whose `app.pid == Some(std::process::id())`, then destroys the window.
  - Off Windows: `focused().is_err()`, `watch_focus(FocusFilter::All, |_| {}).is_err()`.
- [ ] **Step 2: Run, expect FAIL** — `mise exec -- cargo nextest run -p beals-platform --features focus`
- [ ] **Step 3: Implement** — each event's `App` comes from `app_of_window` of the filtered window, which gives lghub-rs's path-or-name and PCPanel-rs's `name`.
- [ ] **Step 4: Run, expect PASS** — same command, plus `--run-ignored only -E 'test(live_focus_hook)'`.
- [ ] **Step 5: Commit** — `feat(beals-platform): focus watch with filter and poll fallback`

---

### Task 8: Session events and flash (feature `session`)

**Files:**
- Create: `crates/beals-platform/src/session.rs`, `src/platform/windows/{session.rs,flash.rs}`

**Interfaces:**
- Consumes: `Hold`, `Release`, limits, `Watch`, `Choice`, `guarded` (Task 3); `app_of_pid` (Task 4)
- Produces:
  - `pub enum SessionEvent { Locked(bool), Sleeping(Hold), Woke, DisplayOn(bool), Ending(Hold) }`
  - `pub fn watch_session(on: impl FnMut(SessionEvent) + Send + 'static) -> Result<Watch, Unsupported>` (backend `"window"`, thread `beals-session`; `missing()` holds `EventKind::Display` when `RegisterPowerSettingNotification` fails)
  - `pub(crate) fn start_session(limits: (Duration, Duration), on: …) -> Result<(Watch, isize /*hwnd, for tests*/), Unsupported>`; `watch_session` passes `(SLEEP_HOLD_LIMIT, ENDING_HOLD_LIMIT)`
  - `pub(crate) fn kind_of(msg: u32, wparam: usize) -> Option<Message>` where `enum Message { Lock, Unlock, Suspend, Resume, PowerSetting, QueryEnd, End(bool /*really ending*/), Tick }`
  - `beals_platform::windows::watch_flash(on: impl FnMut(App) + Send + 'static) -> Result<Watch, Unsupported>` (backend `"shellhook"`, thread `beals-flash`)
  - The window class is registered once per process (`OnceLock`), so several watches can run at once.

- [ ] **Step 1: Write the failing tests**
  - Port pc `system_win.rs` tests `a_resume_rechecks_until_it_reads_unlocked` and `the_lock_poll_needs_three_readings_and_an_unlock_first` unchanged.
  - `each_window_message_is_classified`: `kind_of` for `WM_WTSSESSION_CHANGE` with `WTS_SESSION_LOCK`/`UNLOCK`; `WM_POWERBROADCAST` with `PBT_APMSUSPEND`/`PBT_APMRESUMEAUTOMATIC`/`PBT_APMRESUMESUSPEND`/`PBT_POWERSETTINGCHANGE`; `WM_QUERYENDSESSION`; `WM_ENDSESSION` with wparam 0 and 1.
  - `a_recheck_is_skipped_when_none_is_pending` (M25): with no recheck pending, a tick does not call the input-desktop reader (count calls through an injected `impl FnMut() -> bool`).
  - Own-window tests: messages go to the hwnd from `start_session` through `SendMessageW`, with limits `(300 ms, 300 ms)`:
    - `query_end_session_is_always_allowed`: returns 1.
    - `a_cancelled_logoff_sends_nothing`: `WM_ENDSESSION` wparam 0 → no event within 200 ms.
    - `logoff_waits_for_the_hold`: the callback sends the `Ending` hold to the test thread, which drops it after 150 ms; the `SendMessageW(WM_ENDSESSION, 1)` call took between 150 ms and 300 ms.
    - `logoff_gives_up_at_the_limit`: the hold is never dropped (kept in a `Vec`); the call took between 300 ms and 800 ms.
    - `sleep_waits_for_the_hold`: the same with `PBT_APMSUSPEND` and `Sleeping`.
    - `waking_sends_woke_then_the_lock_state`: `PBT_APMRESUMEAUTOMATIC` → `Woke`, then `Locked(_)`.
    - `two_session_watches_run_at_once`: start two, send each a lock message; each callback sees only its own; drop both; a third starts.
    - `a_panicking_callback_ends_only_its_watch`: the callback panics on the first event; the process lives; dropping the `Watch` returns within 2 s.
  - `live_flash_watch_starts_and_stops` (`#[ignore]`): `watch_flash(|_| {})` is `Ok`; drop returns within 2 s.
  - Off Windows: `watch_session(|_| {}).is_err()`.
- [ ] **Step 2: Run, expect FAIL** — `mise exec -- cargo nextest run -p beals-platform --features session`
- [ ] **Step 3: Implement** — port pc `system_win.rs` (`Window`, `tick`, `resumed`, `LockPoll`, `Recheck`, `input_desktop_locked`, display registration, 1 s timer) without the shell-hook and `Focused`/`Flashed` parts, which go to `flash.rs`. Holds: on `Suspend` and on `End(true)`, call the callback with a new `Hold`, then `Release::wait(limit)` inside the window procedure. M24: in `close()`, unregister session and power notifications **before** `DestroyWindow`. M25: check that a recheck is pending before reading the input desktop.
- [ ] **Step 4: Run, expect PASS** — same command, plus `--run-ignored only -E 'test(live_flash)'`.
- [ ] **Step 5: Commit** — `feat(beals-platform): session events with holds, and the flash watch`

---

### Task 9: Unsupported elsewhere, README, follow-ups, final checks

**Files:**
- Modify: `crates/beals-platform/src/platform/unsupported.rs`, `src/lib.rs`
- Create: `crates/beals-platform/README.md`, `docs/superpowers/plans/2026-12-15-beals-platform-followups.md`

**Interfaces:**
- Consumes: everything above.

- [ ] **Step 1: Write the off-Windows test** — `every_neutral_call_is_unsupported_here` (`#[cfg(not(windows))]`, all features): `focused`, `watch_focus`, `watch_session`, `watch_windows`, `app_windows`, `processes` are `Err`, each displaying `"not supported on this OS"`; `user_id()` and `is_elevated()` are `Ok`. Run it in WSL if available (`cargo nextest run -p beals-platform --all-features`), else rely on CI.
- [ ] **Step 2: Write the README** — included in `lib.rs` under `#![cfg_attr(all(feature = "focus", feature = "session", feature = "windows-list", feature = "processes", feature = "priority"), doc = include_str!("../README.md"))]` (as beals-files does). `no_run` examples, Windows-only lines under `#[cfg(windows)]`:
  - lghub-rs: `watch_focus(FocusFilter::All, …)` into a tokio unbounded channel, falling back to its own poll on `Err`; `watch_session` turning lights off on `Locked(true)`/`Sleeping(hold)`, dropping the hold after the writes.
  - PCPanel-rs: `watch_focus(FocusFilter::AppWindows, …)` using `app.name`; `watch_session` with `Ending(hold)` → `beals_daemon::Shutdown` request, the hold dropped after the stop plan; `missing()` logged.
  - alt-tab: `WindowEventHook::install` on its list thread; `windows::listed`; `raise_process` and `raise_gpu_priority` reports logged.
  - The rule: keep `ENDING_HOLD_LIMIT` equal to `beals-daemon`'s `LOGOFF_LIMIT`.
- [ ] **Step 3: Write the follow-ups file** — from the spec's Follow-ups section: macOS and Linux backends (the spec's Other OSes table is the starting point); `force_stop` on `beals_platform::Process`; whether the flash shell hook survives an Explorer restart; anything found while building.
- [ ] **Step 4: Full check** (once, at the end)
  - `mise run lint` — Expected: no warnings.
  - `mise run test` — Expected: PASS (features check, path guard, nextest, doc tests).
  - `mise exec -- cargo nextest run -p beals-platform --all-features --run-ignored only -E 'test(/live_/) and not test(live_focus_follows)'` — Expected: PASS (read-only live tests).
  - `git grep -nIE '[A-Za-z]:[\\/][A-Za-z]|/mnt/|/home/|/Users/' -- . ':!CLAUDE.md'` — Expected: no new hits. <!-- path-ok -->
  - `graphify update .`
- [ ] **Step 5: Commit** — `docs(beals-platform): README, follow-ups; unsupported on Linux and macOS`
