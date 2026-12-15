//! Safe config-file handling: a save that never overwrites a file someone else changed.
//!
//! The always-on core is [`Fs`] and [`RealFs`]. Optional features (none on by default) add more.

mod fs;
mod platform;

pub use fs::{Fs, RealFs, Replaced, is_temp_name};
