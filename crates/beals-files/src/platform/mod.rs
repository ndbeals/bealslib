//! The calls that differ by operating system.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{create_private_dir, create_private_file, rename_no_replace};
#[cfg(all(windows, test))]
pub(crate) use windows::{dacl_of, private_dacl};
