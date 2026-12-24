//! Taskbar flashes from the shell hook, on a hidden window on thread `beals-flash` (PCPanel-rs
//! `system_win.rs`). The `WinEvent` hook has no flash event.
#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::io;
use std::sync::Mutex;
use std::thread::LocalKey;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, DeregisterShellHookWindow, GetWindowThreadProcessId,
    HSHELL_HIGHBIT, HSHELL_REDRAW, MSGFLT_ALLOW, RegisterShellHookWindow, RegisterWindowMessageW,
};
use windows::core::{PCWSTR, w};

use super::hidden::{self, Callback, Hidden, Messages};
use super::process::app_of_pid;
use crate::{App, Unsupported, Watch};

/// A taskbar button flashes.
const HSHELL_FLASH: u32 = HSHELL_REDRAW | HSHELL_HIGHBIT;

static CLASS: Mutex<bool> = Mutex::new(false);

struct Flash {
    /// The `"SHELLHOOK"` message number.
    shell_message: u32,
    on: Callback<App>,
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

impl Messages for Flash {
    fn slot() -> &'static LocalKey<RefCell<Option<Flash>>> {
        &FLASH
    }

    fn always(hwnd: HWND, msg: u32) -> bool {
        if let Some((taskbar_created, register_again)) = TASKBAR_CREATED.get()
            && msg == taskbar_created
        {
            register_again(hwnd);
            return true;
        }
        false
    }

    unsafe fn message(
        &mut self,
        _: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        if msg != self.shell_message {
            return None;
        }
        if u32::try_from(wparam.0) == Ok(HSHELL_FLASH) {
            self.flashed(HWND(lparam.0 as _));
        }
        Some(LRESULT(0))
    }

    fn unregister(&mut self, hwnd: HWND) {
        // First: dropping the app's callback may pump messages, and must not register it again.
        TASKBAR_CREATED.take();
        // SAFETY: any handle is fine: one that isn't registered only fails the call.
        let _ = unsafe { DeregisterShellHookWindow(hwnd) };
    }
}

/// Makes the flash window, which `register` registers with the shell (`register_shell_hook`, but a
/// test's own).
fn open(register: fn(HWND) -> bool, on: Callback<App>) -> io::Result<Hidden<Flash>> {
    // SAFETY: the string is a static, NUL-terminated literal.
    let taskbar_created = unsafe { message(w!("TaskbarCreated")) }?;
    // SAFETY: as above.
    let shell_message = unsafe { message(w!("SHELLHOOK")) }?;
    let flash = Flash { shell_message, on };
    // SAFETY: the name is a static literal.
    let window = unsafe { Hidden::create(w!("beals-platform-flash"), &CLASS, flash) }?;
    // Explorer runs at medium integrity, so a window of an elevated process would not get its
    // message; the most another program can do with it is make us register again. A failure only
    // leaves an elevated app without the re-registration.
    // SAFETY: `window` is the live window this thread just made; no filter struct is asked for.
    let _ =
        unsafe { ChangeWindowMessageFilterEx(window.hwnd(), taskbar_created, MSGFLT_ALLOW, None) };
    TASKBAR_CREATED.set(Some((taskbar_created, register_again)));
    if !register(window.hwnd()) {
        return Err(io::Error::last_os_error());
    }
    Ok(window)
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

impl Flash {
    fn flashed(&mut self, window: HWND) {
        let pid_of = || {
            let mut pid = 0;
            // SAFETY: `pid` is a live local; a window closed since leaves it 0.
            unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
            pid
        };
        let pid = pid_of();
        if pid == 0 {
            return;
        }
        let app = app_of_pid(pid);
        // The window outlived the read, so its process did too: the pid wasn't reused meanwhile.
        if pid_of() != pid {
            return;
        }
        self.on.call(app);
    }
}

/// The flash window on thread `beals-flash`, which `register` registers with the shell; also
/// returns the window's handle, for tests.
fn start_flash(
    register: fn(HWND) -> bool,
    on: impl FnMut(App) + Send + 'static,
) -> Result<(Watch, isize), Unsupported> {
    hidden::start("beals-flash", "shellhook", on, move |on| {
        Ok((open(register, on)?, vec![]))
    })
}

pub(crate) fn watch_attention(on: impl FnMut(App) + Send + 'static) -> Result<Watch, Unsupported> {
    start_flash(register_shell_hook, on).map(|(watch, _)| watch)
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    use super::super::msgloop::tests::{drop_thread_messages, drops_during_the_callback};
    use super::*;

    /// Tells the flash window `hwnd` that a taskbar button flashes, its own, as the shell would.
    fn send_flash(hwnd: isize) {
        // SAFETY: the string is a static, NUL-terminated literal.
        let shell_message = unsafe { message(w!("SHELLHOOK")) }.unwrap();
        // SAFETY: `hwnd` is a window a test started; SendMessageW waits for its window procedure,
        // and to a window that is gone it just returns 0.
        unsafe {
            SendMessageW(
                HWND(hwnd as *mut c_void),
                shell_message,
                Some(WPARAM(HSHELL_FLASH as usize)),
                Some(LPARAM(hwnd)),
            )
        };
    }

    /// The window isn't registered with the shell, so this needs no Explorer: the test sends the
    /// flash, of a window of this process, itself.
    #[test]
    fn a_flash_watch_stops_though_its_callback_drops_the_quit_message() {
        let (tx, running) = mpsc::channel();
        let (watch, hwnd) = start_flash(|_| true, move |_| drop_thread_messages(&tx)).unwrap();
        thread::spawn(move || send_flash(hwnd));
        drops_during_the_callback(watch, &running);
    }

    thread_local! {
        static REGISTERED: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    }

    /// Explorer broadcasts `TaskbarCreated` after a restart; the window registers again. A real
    /// Explorer restart is not tested: the registration itself is the test's own.
    #[test]
    fn taskbar_created_registers_the_window_again() {
        let class = Mutex::new(false);
        // SAFETY: the string is a static, NUL-terminated literal.
        let taskbar_created = unsafe { message(w!("TaskbarCreated")) }.unwrap();
        // SAFETY: as above.
        let shell_message = unsafe { message(w!("SHELLHOOK")) }.unwrap();
        let flash = Flash {
            shell_message,
            on: Callback::new(|_| {}),
        };
        // SAFETY: the name is a static literal.
        let window =
            unsafe { Hidden::create(w!("beals-platform-test-flash-taskbar"), &class, flash) }
                .unwrap();
        TASKBAR_CREATED.set(Some((taskbar_created, |window| {
            REGISTERED.with_borrow_mut(|all| all.push(window));
        })));
        let send = |msg| {
            // SAFETY: a plain call to this thread's own live window.
            unsafe { SendMessageW(window.hwnd(), msg, None, None) };
        };
        send(taskbar_created - 1);
        assert!(REGISTERED.with_borrow(Vec::is_empty), "another message");
        send(taskbar_created);
        assert_eq!(REGISTERED.with_borrow(Clone::clone), [window.hwnd()]);
        // The app's callback may pump messages, so it can arrive while the state is borrowed.
        REGISTERED.with_borrow_mut(Vec::clear);
        window.with(|_| send(taskbar_created));
        assert_eq!(
            REGISTERED.with_borrow(Clone::clone),
            [window.hwnd()],
            "while borrowed"
        );
    }

    /// Registers a shell-hook window of its own and drops it; reads nothing.
    #[test]
    #[ignore = "live: registers a shell hook window with Explorer"]
    fn live_flash_watch_starts_and_stops() {
        let watch = watch_attention(|_| {}).unwrap();
        assert_eq!(watch.backend(), "shellhook");
        let (done, dropped) = mpsc::channel();
        thread::spawn(move || {
            drop(watch);
            let _ = done.send(());
        });
        dropped
            .recv_timeout(Duration::from_secs(2))
            .expect("dropping the watch took over 2 s");
    }
}
