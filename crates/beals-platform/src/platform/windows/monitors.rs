//! Facts about monitors (PCPanel-rs `os/displays.rs` and the overlay's `win32.rs`, alt-tab `windows.rs` and
//! `surface.rs`).
#![allow(unsafe_code)]

use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, IsWindow, MONITORINFOF_PRIMARY};
use windows::core::BOOL;

use super::{raw, size_u32, window_id};
use crate::{Area, Monitor, MonitorId, Unsupported, WindowId};

pub(crate) fn monitors() -> Result<Vec<Monitor>, Unsupported> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    let list = LPARAM(&raw mut handles as isize);
    // SAFETY: `add_monitor` gets the live list it needs, uses it only during this call, and runs on this thread,
    // which doesn't touch the list meanwhile.
    let listed = unsafe { EnumDisplayMonitors(None, None, Some(add_monitor), list) };
    if !listed.as_bool() {
        return Err(Unsupported {
            tried: vec![("EnumDisplayMonitors", "it failed".into())],
        });
    }
    Ok(handles.into_iter().filter_map(read).collect())
}

/// # Safety
/// `handles` points to a live `Vec<HMONITOR>` that nothing else uses during the call.
unsafe extern "system" fn add_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    handles: LPARAM,
) -> BOOL {
    // SAFETY: the caller promises it: `monitors` passes its list, and waits for EnumDisplayMonitors.
    let handles = unsafe { &mut *(handles.0 as *mut Vec<HMONITOR>) };
    handles.push(monitor);
    true.into()
}

pub(crate) fn monitor_under_mouse() -> Result<Option<Monitor>, Unsupported> {
    let mut at = POINT::default();
    // SAFETY: `at` is a live local the call writes to.
    if unsafe { GetCursorPos(&raw mut at) }.is_err() {
        return Ok(None);
    }
    // SAFETY: plain values.
    Ok(read(unsafe {
        MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST)
    }))
}

pub(crate) fn monitor_of_window(window: WindowId) -> Result<Option<Monitor>, Unsupported> {
    // Asked first: for a closed window Windows names some monitor.
    // SAFETY: a plain query. A handle that isn't a window gives false.
    if !unsafe { IsWindow(Some(raw(window))) }.as_bool() {
        return Ok(None);
    }
    // SAFETY: a plain query.
    Ok(read(unsafe {
        MonitorFromWindow(raw(window), MONITOR_DEFAULTTONEAREST)
    }))
}

/// `None` once the monitor is gone.
fn read(monitor: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_u32::<MONITORINFOEXW>();
    // SAFETY: `cbSize` says that this is the larger struct, which starts with a MONITORINFO, and the pointer
    // may write all of it.
    let known = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) };
    if !known.as_bool() {
        return None;
    }
    let (mut dpi, mut dpi_y) = (0, 0);
    // SAFETY: two live locals the call writes to.
    let scale =
        unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi, &raw mut dpi_y) };
    let name = info.szDevice;
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Some(Monitor {
        // The same number as a window's: sign-extended, so `hmonitor` gives the handle back.
        id: MonitorId(window_id(monitor.0 as isize).0),
        name: String::from_utf16_lossy(&name[..end]),
        bounds: area(info.monitorInfo.rcMonitor),
        work_area: area(info.monitorInfo.rcWork),
        // It is the same both ways, by Microsoft's documentation.
        scale: if scale.is_ok() && dpi > 0 {
            dpi as f32 / 96.0
        } else {
            1.0
        },
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    })
}

fn area(rect: RECT) -> Area {
    Area {
        x: rect.left,
        y: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
    };
    use windows::core::w;

    use super::*;

    #[test]
    fn a_window_is_on_its_monitor_until_it_closes() {
        let primary = monitors().unwrap().into_iter().find(|m| m.primary);
        // SAFETY: a built-in class and plain arguments. It is never shown.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let id = window_id(window.0 as isize);
        assert_eq!(monitor_of_window(id).unwrap(), primary);
        // SAFETY: this thread made the window.
        unsafe { DestroyWindow(window) }.unwrap();
        assert_eq!(monitor_of_window(id).unwrap(), None);
    }
}
