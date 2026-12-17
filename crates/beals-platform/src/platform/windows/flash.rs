//! Taskbar flashes from the shell hook, on a hidden window on thread `beals-flash` (PCPanel-rs
//! `system_win.rs`). The `WinEvent` hook has no flash event.
#![allow(unsafe_code)]

use std::cell::RefCell;
use std::io;
use std::sync::{Mutex, mpsc};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DeregisterShellHookWindow, GetWindowThreadProcessId, HSHELL_HIGHBIT,
    HSHELL_REDRAW, PostQuitMessage, RegisterShellHookWindow, RegisterWindowMessageW,
};
use windows::core::w;

use super::msgloop::spawn_loop;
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

thread_local! {
    static FLASH: RefCell<Option<Flash>> = const { RefCell::new(None) };
}

/// The shell-hook window, kept on its thread: dropping it deregisters, then destroys the window.
struct ShellHook(Hidden);

impl Drop for ShellHook {
    fn drop(&mut self) {
        // SAFETY: `self.0` is this thread's live window; deregistering one never registered fails.
        let _ = unsafe { DeregisterShellHookWindow(self.0.hwnd()) };
        FLASH.take();
    }
}

fn open(on: Box<dyn FnMut(App)>) -> io::Result<ShellHook> {
    // SAFETY: the name is a static literal, and `window_proc` takes any message Windows sends.
    let window = unsafe { Hidden::create(w!("beals-platform-flash"), &CLASS, Some(window_proc)) }?;
    // SAFETY: the string is a static, NUL-terminated literal.
    let shell_message = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
    if shell_message == 0 {
        return Err(io::Error::last_os_error());
    }
    FLASH.set(Some(Flash {
        shell_message,
        on: Some(on),
    }));
    let hook = ShellHook(window);
    // SAFETY: `hook.0` is the live window this thread just made.
    if !unsafe { RegisterShellHookWindow(hook.0.hwnd()) }.as_bool() {
        return Err(io::Error::last_os_error());
    }
    Ok(hook)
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
    let handled = FLASH.with(|cell| {
        let mut flash = cell.try_borrow_mut().ok()?;
        let flash = flash.as_mut().filter(|f| f.shell_message == msg)?;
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
pub fn watch_flash(on: impl FnMut(App) + Send + 'static) -> Result<Watch, Unsupported> {
    let failed = |e: io::Error| Unsupported {
        tried: vec![("shellhook", e.to_string())],
    };
    let (opened_tx, opened) = mpsc::channel();
    let (_, thread) = spawn_loop("beals-flash", move || {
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
        Box::new(move || post_stop(hwnd)),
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
