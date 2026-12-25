//! The monitors, and which one a window or the mouse is on.

use crate::{Unsupported, WindowId, platform};

/// A monitor, by the OS's own number. It can change when monitors are plugged in or out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MonitorId(pub(crate) u64);

/// A rectangle on the desktop, in the pixels that this process sees: real ones if it is DPI-aware for each
/// monitor, else scaled ones. Left of or above the primary monitor, places are below 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Monitor {
    pub id: MonitorId,
    /// Windows' name for it, such as `\\.\DISPLAY2`. It isn't the model's name.
    pub name: String,
    pub bounds: Area,
    /// `bounds` without the taskbar and other docked bars.
    pub work_area: Area,
    /// 1.0 is 96 DPI, 1.5 is 150 %. Always the primary monitor's, or 1.0, in a process that isn't DPI-aware for each
    /// monitor.
    pub scale: f32,
    pub primary: bool,
}

/// Every monitor of the desktop, in the OS's order.
///
/// # Errors
/// `Unsupported` off Windows, or if Windows doesn't list them.
pub fn monitors() -> Result<Vec<Monitor>, Unsupported> {
    platform::monitors()
}

/// The monitor under the mouse, or `None` when the OS doesn't tell, as on a locked PC.
///
/// # Errors
/// `Unsupported` off Windows.
pub fn monitor_under_mouse() -> Result<Option<Monitor>, Unsupported> {
    platform::monitor_under_mouse()
}

/// The monitor that `window` is on most, or the nearest one if it is on none; for a minimized window, where it
/// was before. `None` once it has closed.
///
/// # Errors
/// `Unsupported` off Windows.
pub fn monitor_of_window(window: WindowId) -> Result<Option<Monitor>, Unsupported> {
    platform::monitor_of_window(window)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Only reads. A PC without a desktop has none, but tests never run there.
    #[test]
    fn one_monitor_is_primary_and_starts_at_zero() {
        let all = monitors().unwrap();
        let primary: Vec<_> = all.iter().filter(|m| m.primary).collect();
        let [primary] = primary[..] else {
            panic!("{all:?}");
        };
        assert_eq!((primary.bounds.x, primary.bounds.y), (0, 0));
        for monitor in &all {
            assert!(monitor.name.starts_with(r"\\.\"), "{monitor:?}");
            assert!(monitor.scale >= 1.0, "{monitor:?}");
            let (all, free) = (monitor.bounds, monitor.work_area);
            assert!(free.width > 0 && free.width <= all.width, "{monitor:?}");
            assert!(free.height > 0 && free.height <= all.height, "{monitor:?}");
        }
        if let Some(mouse) = monitor_under_mouse().unwrap() {
            assert!(all.contains(&mouse), "{mouse:?}");
        }
    }

    #[test]
    fn no_window_is_on_no_monitor() {
        assert_eq!(monitor_of_window(WindowId(0)), Ok(None));
    }
}
