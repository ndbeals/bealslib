//! gpui-kit theme files with keys of an app's own, such as `myapp.panel`.
//!
//! The kit's `ThemeRegistry` loads the same files, and can watch their folder, but drops those keys. [`start`] puts
//! the chosen theme's colours in the app's [`Palette`] and keeps them there.

mod controller;
mod files;
mod keys;
#[cfg(feature = "themes")]
mod kit;

pub use controller::{Choice, Palette, Status, follow, preview, select, start, themes, watch};
pub use files::{ThemeError, ThemeFile, keep_broken, parse, scan};
pub use keys::{Alpha, Field, Follow, KeyProblem, Keys};
#[cfg(feature = "themes")]
pub use kit::{KIT_THEMES, KIT_THEMES_LICENSE};
