//! The Win32 calls for an overlay that GPUI doesn't have.
//!
//! A module that may use `unsafe` (the workspace denies it); every block has a `// SAFETY:` comment. They share one
//! thing: the `HWND` comes from a borrowed GPUI `Window`, on its thread, and isn't kept. If the system has closed that
//! window by then, the calls fail.
#![allow(unsafe_code)]

use std::ffi::c_void;

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{COLORREF, ERROR_SUCCESS, GetLastError, HWND, SetLastError};
use windows::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DwmSetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW,
    WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

fn hwnd(window: &Window) -> Result<HWND, String> {
    // Not `window.window_handle()`: GPUI's `Window` has its own of that name, with another type.
    let handle = HasWindowHandle::window_handle(window).map_err(|e| e.to_string())?;
    match handle.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(HWND(handle.hwnd.get() as *mut c_void)),
        other => Err(format!("unexpected window handle: {other:?}")),
    }
}

pub fn remove_frame(window: &Window) -> Result<(), String> {
    let hwnd = hwnd(window)?;
    let policy = DWMNCRP_DISABLED;
    // SAFETY: `hwnd` as in the module's comment. The pointer is to `policy`, which outlives the call, and the size is
    // that of `policy`.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&raw const policy).cast(),
            size_of_val(&policy) as u32,
        )
    }
    .map_err(|e| format!("DwmSetWindowAttribute: {e}"))
}

fn check_last_error(call: &str) -> Result<(), String> {
    // SAFETY: only reads this thread's last error.
    let error = unsafe { GetLastError() };
    if error == ERROR_SUCCESS {
        return Ok(());
    }
    Err(format!("{call}: Win32 error {}", error.0))
}

pub fn click_through(window: &Window) -> Result<(), String> {
    let hwnd = hwnd(window)?;

    // Both calls give the (previous) value, so 0 is a failure only if the thread's last error changed: clear that first.
    // SAFETY: only writes this thread's last error.
    unsafe { SetLastError(ERROR_SUCCESS) };
    // SAFETY: `hwnd` as in the module's comment; no pointers.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
    if style == 0 {
        // Else GPUI's own styles would be written over.
        check_last_error("GetWindowLongPtrW")?;
    }
    // Added to GPUI's own extended styles (topmost, tool window).
    let style = style | (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;

    // SAFETY: only writes this thread's last error.
    unsafe { SetLastError(ERROR_SUCCESS) };
    // SAFETY: `hwnd` as in the module's comment; no pointers.
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style) };
    if previous == 0 {
        check_last_error("SetWindowLongPtrW")?;
    }

    // A layered window is invisible until its attributes are set. 255 is opaque: GPUI's own alpha is what shows.
    // SAFETY: `hwnd` as in the module's comment; no pointers.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) }
        .map_err(|e| format!("SetLayeredWindowAttributes: {e}"))
}
