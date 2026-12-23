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

/// The icon the window itself has, in the size it has. It asks the window's app, waiting at most
/// `budget` (and at most 20 ms for each of two questions), and subtracts what it used. `None` if it
/// has none, as the windows of packaged (Store) apps do: use `app_icon` for those.
///
/// # Errors
/// `Unsupported` off Windows.
pub fn window_icon(window: WindowId, budget: &mut Duration) -> Result<Option<Icon>, Unsupported> {
    platform::window_icon(window, budget)
}

/// The icon of the packaged (Store) app with this id (`App::id`, a Windows AUMID), `side` pixels
/// square, but at most 48. Often on a tile of the app's colour. `None` for another kind of app: its
/// exe has the icon. The first call in a process can take a few hundred ms, and later ones tens, so
/// cache what it gives.
///
/// # Errors
/// `Unsupported` off Windows.
pub fn app_icon(id: &str, side: u16) -> Result<Option<Icon>, Unsupported> {
    platform::app_icon(id, side)
}

/// The first icon inside the program, `side` pixels square. `None` if it has none or can't be read.
///
/// # Errors
/// `Unsupported` off Windows.
pub fn exe_icon(exe: &Path, side: u16) -> Result<Option<Icon>, Unsupported> {
    platform::exe_icon(exe, side)
}

/// The OS's icon for a program without one.
///
/// # Errors
/// `Unsupported` off Windows.
pub fn default_icon() -> Result<Option<Icon>, Unsupported> {
    platform::default_icon()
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
        has_picture(&app_icon(id, 32).unwrap().unwrap(), 32);
        has_picture(&app_icon(id, 256).unwrap().unwrap(), 48);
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
        assert!(default_icon().unwrap().is_some());
    }
}
