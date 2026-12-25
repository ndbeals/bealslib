//! GUI code shared by apps on [gpui-kit](https://gpui-kit.com), with its `gpui-fast` backend.
//!
//! Empty on macOS: CI builds the macOS tests on Linux, which can't link GPUI there. The code itself has nothing
//! against macOS.
#![cfg(not(target_os = "macos"))]

// The README's examples are doc tests.
#[cfg(all(doctest, feature = "icons", feature = "settings", feature = "testing"))]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod assets;
mod contrast;
#[cfg(feature = "icons")]
mod icon_cache;
#[cfg(feature = "icons")]
mod icons;
mod overlay;
#[cfg(feature = "settings")]
pub mod settings;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod theme;

pub use assets::{Embedded, load_fonts};
pub use contrast::{contrast, readable};
#[cfg(feature = "icons")]
pub use icon_cache::IconCache;
#[cfg(feature = "icons")]
pub use icons::icon_image;
pub use overlay::{click_through, overlay_options, remove_frame};
