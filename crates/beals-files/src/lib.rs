//! Safe config-file handling: a save that never overwrites a file someone else changed.
//!
//! The always-on core is [`Fs`] and [`RealFs`]. Optional features (none on by default) add more.
//!
//! The README below is checked as doc tests when `watch`, `backup`, `history`, `serde-file`,
//! `memory` and `testing` are all on (`mise run test`).
#![cfg_attr(
    all(
        feature = "watch",
        feature = "backup",
        feature = "history",
        feature = "serde-file",
        feature = "memory",
        feature = "testing"
    ),
    doc = include_str!("../README.md")
)]

#[cfg(feature = "backup")]
mod backup;
#[cfg(feature = "watch")]
mod file_watch;
#[cfg(unix)]
mod for_user;
mod fs;
#[cfg(feature = "history")]
mod history;
pub mod links;
#[cfg(feature = "memory")]
mod memory;
mod platform;
#[cfg(feature = "serde-file")]
pub mod serde_file;
#[cfg(feature = "serde-file")]
mod state_file;
#[cfg(feature = "testing")]
mod testing;
#[cfg(feature = "watch")]
mod watch;

#[cfg(feature = "backup")]
pub use backup::{BackupFolder, BackupName, BackupRules, Backups};
#[cfg(feature = "watch")]
pub use file_watch::{FileChanges, FileWatch, file_changes, watch_files};
pub use fs::{EntryKind, Fs, Meta, RealFs, Replaced, Times, is_temp_name, refuse_read_only};
#[cfg(feature = "history")]
pub use history::{History, Step};
#[cfg(feature = "memory")]
pub use memory::{Changed, MemoryFs, OverlayFs};
#[cfg(feature = "serde-file")]
pub use state_file::StateFile;
#[cfg(feature = "testing")]
pub use testing::{Op, TestFs};
#[cfg(feature = "watch")]
pub use watch::{Hints, LONGEST, Places, QUIET, Quiet, RESCAN_EVERY, Timing, Watching};
