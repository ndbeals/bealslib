//! Taskbar flashes from the shell hook, on a hidden window on thread `beals-flash` (PCPanel-rs
//! `system_win.rs`). The `WinEvent` hook has no flash event.
#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::io;
use std::sync::{Mutex, mpsc};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, DefWindowProcW, DeregisterShellHookWindow,
    GetWindowThreadProcessId, HSHELL_HIGHBIT, HSHELL_REDRAW, MSGFLT_ALLOW, PostQuitMessage,
    RegisterShellHookWindow, RegisterWindowMessageW,
};
use windows::core::{PCWSTR, w};

use super::msgloop::{Stop, spawn_loop};
use super::process::app_of_pid;
use super::session::{Hidden, post_stop, stop_or_close};
use crate::watch::guarded;
use crate::{App, Unsupported, Watch};

/// A taskbar button flashes.
const HSHELL_FLASH: u32 = HSHELL_REDRAW | HSHELL_HIGHBIT;

static CLASS: Mutex<bool> = Mutex::new(false);

struct Flash {
    /// The `"SHELLHOOK"` message number.
    shell_message: u32,
    /// `None` once it has panicked.
    on: Option<Box<dyn FnMut(App)>>,
}

/// The `TaskbarCreated` message number and what handles it.
type OnTaskbarCreated = (u32, fn(HWND));

thread_local! {
    static FLASH: RefCell<Option<Flash>> = const { RefCell::new(None) };
    /// The `"TaskbarCreated"` message number and what handles it (`register_again`, but a test's
    /// own). Explorer sends the message to every top-level window when it makes its taskbar: after
    /// a restart, which may have lost the shell-hook registrations, and also when the primary
    /// display's DPI changes. Apart from `FLASH`, which is borrowed while the app's callback runs,
    /// and that callback may pump messages.
    static TASKBAR_CREATED: Cell<Option<OnTaskbarCreated>> = const { Cell::new(None) };
}

/// The shell-hook window, kept on its thread: dropping it deregisters, then destroys the window.
struct ShellHook(Hidden);

impl Drop for ShellHook {
    fn drop(&mut self) {
        // First: dropping the app's callback may pump messages, and must not register it again.
        TASKBAR_CREATED.take();
        // SAFETY: `self.0` is this thread's live window; deregistering one never registered fails.
        let _ = unsafe { DeregisterShellHookWindow(self.0.hwnd()) };
        FLASH.take();
    }
}

fn open(on: Box<dyn FnMut(App)>) -> io::Result<ShellHook> {
    // SAFETY: the name is a static literal, and `window_proc` takes any message Windows sends.
    let window = unsafe { Hidden::create(w!("beals-platform-flash"), &CLASS, Some(window_proc)) }?;
    // SAFETY: the string is a static, NUL-terminated literal.
    let taskbar_created = unsafe { message(w!("TaskbarCreated")) }?;
    // Explorer runs at medium integrity, so a window of an elevated process would not get its
    // message; the most another program can do with it is make us register again. A failure only
    // leaves an elevated app without the re-registration.
    // SAFETY: `window` is the live window this thread just made; no filter struct is asked for.
    let _ =
        unsafe { ChangeWindowMessageFilterEx(window.hwnd(), taskbar_created, MSGFLT_ALLOW, None) };
    // SAFETY: the string is a static, NUL-terminated literal.
    let shell_message = unsafe { message(w!("SHELLHOOK")) }?;
    TASKBAR_CREATED.set(Some((taskbar_created, register_again)));
    FLASH.set(Some(Flash {
        shell_message,
        on: Some(on),
    }));
    let hook = ShellHook(window);
    if !register_shell_hook(hook.0.hwnd()) {
        return Err(io::Error::last_os_error());
    }
    Ok(hook)
}

/// The number of the registered window message `name`.
///
/// # Safety
/// `name` is a NUL-terminated string.
unsafe fn message(name: PCWSTR) -> io::Result<u32> {
    // SAFETY: the caller promises a NUL-terminated string.
    match unsafe { RegisterWindowMessageW(name) } {
        0 => Err(io::Error::last_os_error()),
        number => Ok(number),
    }
}

fn register_shell_hook(window: HWND) -> bool {
    // SAFETY: any handle is fine: one that isn't a live window of this thread only fails the call.
    unsafe { RegisterShellHookWindow(window) }.as_bool()
}

/// Registers `window` after a `TaskbarCreated`, first removing a registration that survived (a
/// DPI change sends it too), so the window is never registered twice. A failure has nobody to
/// report to, so it is ignored.
fn register_again(window: HWND) {
    // SAFETY: any handle is fine: one that isn't registered only fails the call.
    let _ = unsafe { DeregisterShellHookWindow(window) };
    let _ = register_shell_hook(window);
}

/// # Safety
/// Only Windows calls it, with a message for a window of this thread.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if stop_or_close(msg) {
        return LRESULT(0);
    }
    if let Some((taskbar_created, register_again)) = TASKBAR_CREATED.get()
        && msg == taskbar_created
    {
        register_again(hwnd);
        return LRESULT(0);
    }
    let handled = FLASH.with(|cell| {
        let mut flash = cell.try_borrow_mut().ok()?;
        let flash = flash.as_mut()?;
        if msg != flash.shell_message {
            return None;
        }
        if u32::try_from(wparam.0) == Ok(HSHELL_FLASH) {
            flash.flashed(HWND(lparam.0 as _));
        }
        Some(LRESULT(0))
    });
    // SAFETY: forwarding a message our own window received, with its original arguments.
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

impl Flash {
    fn flashed(&mut self, window: HWND) {
        let pid_of = || {
            let mut pid = 0;
            // SAFETY: `pid` is a live local; a window closed since leaves it 0.
            unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
            pid
        };
        let Some(on) = &mut self.on else { return };
        let pid = pid_of();
        if pid == 0 {
            return;
        }
        let app = app_of_pid(pid);
        // The window outlived the read, so its process did too: the pid wasn't reused meanwhile.
        if pid_of() != pid {
            return;
        }
        if guarded(|| on(app)).is_none() {
            // What the callback captured can panic too, as it is dropped.
            let on = self.on.take();
            let _ = guarded(move || drop(on));
            // SAFETY: plain call; sets this thread's quit flag.
            unsafe { PostQuitMessage(0) };
        }
    }
}

/// Calls `on` with the app whose taskbar button flashes, on thread `beals-flash`, until the
/// `Watch` is dropped. It uses Explorer's shell hook, so it needs Explorer running.
///
/// # Errors
/// `Unsupported` when the hidden window, the shell hook or the thread can't be created, such as
/// when Explorer isn't running.
pub fn watch_flash(mut on: impl FnMut(App) + Send + 'static) -> Result<Watch, Unsupported> {
    let failed = |e: io::Error| Unsupported {
        tried: vec![("shellhook", e.to_string())],
    };
    let stop = Stop::default();
    let stopped = stop.clone();
    let (opened_tx, opened) = mpsc::channel();
    let (_, thread) = spawn_loop("beals-flash", move || {
        let on = move |app| stopped.unless_stopped(|| on(app));
        let hook = open(Box::new(on))?;
        let _ = opened_tx.send(hook.0.hwnd().0 as isize);
        Ok(hook)
    })
    .map_err(failed)?;
    // Sent before the thread reported ready.
    let hwnd = opened.recv().map_err(|e| failed(io::Error::other(e)))?;
    Ok(Watch::new(
        "shellhook",
        vec![],
        Box::new(move || stop.stop(|| post_stop(hwnd))),
        thread,
    ))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// What the callback captured is the app's code too, and no panic may leave the window procedure.
    #[test]
    fn a_panic_while_dropping_a_panicked_callback_is_caught() {
        struct PanicsOnDrop;
        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("the captured value's drop");
            }
        }
        let class = Mutex::new(false);
        // SAFETY: the name is a static literal, and `window_proc` takes any message Windows sends.
        let window =
            unsafe { Hidden::create(w!("beals-platform-test-flash"), &class, Some(window_proc)) }
                .unwrap();
        let captured = PanicsOnDrop;
        let mut flash = Flash {
            shell_message: 0,
            on: Some(Box::new(move |_| {
                let _ = &captured;
                panic!("the app's callback")
            })),
        };
        flash.flashed(window.hwnd());
        assert!(flash.on.is_none());
    }

    thread_local! {
        static REGISTERED: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    }

    /// Explorer broadcasts `TaskbarCreated` after a restart; the window registers again. A real
    /// Explorer restart is not tested: the registration itself is the test's own.
    #[test]
    fn taskbar_created_registers_the_window_again() {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        let class = Mutex::new(false);
        // SAFETY: the name is a static literal, and `window_proc` takes any message Windows sends.
        let window = unsafe {
            Hidden::create(
                w!("beals-platform-test-flash-taskbar"),
                &class,
                Some(window_proc),
            )
        }
        .unwrap();
        // SAFETY: the string is a static, NUL-terminated literal.
        let taskbar_created = unsafe { message(w!("TaskbarCreated")) }.unwrap();
        // SAFETY: as above.
        let shell_message = unsafe { message(w!("SHELLHOOK")) }.unwrap();
        TASKBAR_CREATED.set(Some((taskbar_created, |window| {
            REGISTERED.with_borrow_mut(|all| all.push(window));
        })));
        FLASH.set(Some(Flash {
            shell_message,
            on: None,
        }));
        let send = |msg| {
            // SAFETY: a plain call to this thread's own live window.
            unsafe { SendMessageW(window.hwnd(), msg, None, None) };
        };
        send(taskbar_created - 1);
        assert!(REGISTERED.with_borrow(Vec::is_empty), "another message");
        send(taskbar_created);
        assert_eq!(REGISTERED.with_borrow(Clone::clone), [window.hwnd()]);
        // The app's callback may pump messages, so it can arrive while `FLASH` is borrowed.
        REGISTERED.with_borrow_mut(Vec::clear);
        FLASH.with_borrow_mut(|_| send(taskbar_created));
        assert_eq!(
            REGISTERED.with_borrow(Clone::clone),
            [window.hwnd()],
            "while borrowed"
        );
        FLASH.take();
        TASKBAR_CREATED.take();
    }

    /// Registers a shell-hook window of its own and drops it; reads nothing.
    #[test]
    #[ignore = "live: registers a shell hook window with Explorer"]
    fn live_flash_watch_starts_and_stops() {
        let watch = watch_flash(|_| {}).unwrap();
        assert_eq!(watch.backend(), "shellhook");
        let (done, dropped) = mpsc::channel();
        std::thread::spawn(move || {
            drop(watch);
            let _ = done.send(());
        });
        dropped
            .recv_timeout(Duration::from_secs(2))
            .expect("dropping the watch took over 2 s");
    }
}
