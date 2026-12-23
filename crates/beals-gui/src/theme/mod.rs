//! gpui-kit theme files with keys of an app's own, such as `myapp.panel`.
//!
//! The kit's `ThemeRegistry` loads the same files, and can watch their folder, but drops those keys.

mod files;
mod keys;

pub use files::{ThemeError, ThemeFile, keep_broken, parse, scan};
pub use keys::{Alpha, Field, Follow, KeyProblem, Keys};
