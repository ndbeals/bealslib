//! Icons of windows, apps and programs, as plain pixels.

use std::fmt;
use std::path::Path;
use std::time::Duration;

use crate::{Unsupported, WindowId, platform};

/// An icon's pixels: rows from the top, 4 bytes each (blue, green, red, alpha), with straight
/// alpha. That is what GPUI's `RenderImage` takes.
#[derive(Clone, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

// By hand, so a log of an `Icon` isn't thousands of numbers.
impl fmt::Debug for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Icon")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// The icon the window itself has, in the size it has. Asking can mean waiting for the window's app:
/// at most `budget`, from which this subtracts what it used. `None` is common, so always try
/// `app_icon` next: on Windows, packaged (Store) apps' windows have none, and on other OSes windows
/// often have none, or none that another app can read (Wayland: always `None`).
///
/// # Errors
/// `Unsupported` off Windows and Linux.
pub fn window_icon(window: WindowId, budget: &mut Duration) -> Result<Option<Icon>, Unsupported> {
    platform::window_icon(window, budget)
}

/// The icon of the app with this id (`App::id`), `side` pixels square, or smaller if the OS has no
/// such size. `None` if the OS has none for the id: try `exe_icon` next. It can be slow (on Windows a
/// few hundred ms for a process's first call, then tens), so cache what it gives.
///
/// On Windows only packaged (Store) apps have one, at most 48 pixels (28 to 34 for some on Windows 11),
/// without the tile Windows can put behind it: a white one (Settings on Windows 10) needs a dark
/// background. Other apps' icons are in their exes.
///
/// On Linux it is the icon that the app's `.desktop` file names, from the user's icon theme. The file is the
/// one with the id as its name, or else one that has it as `StartupWMClass`.
///
/// # Errors
/// `Unsupported` off Windows and Linux.
pub fn app_icon(id: &str, side: u16) -> Result<Option<Icon>, Unsupported> {
    platform::app_icon(id, side)
}

/// The program's own icon, `side` pixels square, or smaller if the OS has no such size. `None` if it
/// has none or can't be read. On Windows it is the first icon inside the exe.
///
/// On Linux programs have no icons inside. It is that of an app whose `.desktop` file starts a program with
/// the same file name, without telling it to open something. `app_icon` is surer and faster: use it first.
///
/// # Errors
/// `Unsupported` off Windows and Linux.
pub fn exe_icon(exe: &Path, side: u16) -> Result<Option<Icon>, Unsupported> {
    platform::exe_icon(exe, side)
}

/// The OS's icon for a program without one, `side` pixels square, or smaller if the OS has no such
/// size. On Linux it is the icon theme's `application-x-executable`, or `None` without such a theme.
///
/// # Errors
/// `Unsupported` off Windows and Linux.
pub fn default_icon(side: u16) -> Result<Option<Icon>, Unsupported> {
    platform::default_icon(side)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn has_picture(icon: &Icon, side: u32) {
        assert_eq!((icon.width, icon.height), (side, side));
        assert_eq!(icon.bgra.len(), (side * side * 4) as usize);
        assert!(icon.bgra.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    }

    // No test here initialises COM: the calls do it themselves.

    /// The Settings app, which every Windows 10 and 11 has; Windows Server may not have it.
    #[test]
    #[ignore = "live: reads the installed Settings app's icon"]
    fn live_packaged_apps_have_icons() {
        let id =
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
        for asked in [32, 256] {
            let icon = app_icon(id, asked).unwrap().unwrap();
            // Its largest is 48 on Windows 10 and 34 on Windows 11.
            let side = if asked == 32 { 32 } else { icon.width };
            assert!((32..=48).contains(&side), "{side}");
            has_picture(&icon, side);
            assert_eq!(icon.bgra[3], 0, "the corner is clear, so there is no tile");
        }
    }

    #[test]
    fn other_app_ids_have_none() {
        assert_eq!(app_icon("missing_0!App", 32), Ok(None));
        assert_eq!(app_icon("not-packaged", 32), Ok(None));
    }

    #[test]
    fn exe_icons_have_the_size_asked_for() {
        let exe = Path::new(r"C:\Windows\explorer.exe"); // path-ok
        for side in [32, 96] {
            has_picture(&exe_icon(exe, side).unwrap().unwrap(), side.into());
        }
        assert_eq!(exe_icon(Path::new("no such.exe"), 32), Ok(None));
    }

    #[test]
    fn a_closed_window_has_no_icon_but_there_is_a_default() {
        let mut budget = Duration::from_millis(100);
        assert_eq!(window_icon(WindowId(0), &mut budget), Ok(None));
        for side in [32, 96] {
            has_picture(&default_icon(side).unwrap().unwrap(), side.into());
        }
    }
}
