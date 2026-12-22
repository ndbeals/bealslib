#[cfg(unix)]
pub(crate) mod unix;
#[cfg(windows)]
pub(crate) mod windows;
#[cfg(any(windows, test))]
mod windows_entry;

#[cfg(unix)]
pub(crate) use unix::{Proof, entry_registered, register_entry, start_entry, unregister_entry};
#[cfg(windows)]
pub(crate) use windows::{Proof, entry_registered, register_entry, start_entry, unregister_entry};
