/// Reads and writes that end at a deadline.
#[cfg_attr(unix, path = "timed_unix.rs")]
#[cfg_attr(windows, path = "timed_windows.rs")]
pub(crate) mod timed;
#[cfg(unix)]
pub(crate) mod unix;
#[cfg(windows)]
pub(crate) mod windows;
