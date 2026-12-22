//! The calls that differ by operating system.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{create_private_dir, create_private_file, rename_no_replace};
#[cfg(all(windows, test))]
pub(crate) use windows::{dacl_of, private_dacl};

#[cfg(unix)]
pub(crate) mod nofollow;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::{
    copy_mode, copy_owner, create_private_dir, create_private_file, is_root, rename_no_replace,
    rename_no_replace_in, set_owner, sync_dir,
};
