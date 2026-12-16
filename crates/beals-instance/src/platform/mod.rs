#[cfg(unix)]
pub(crate) mod nofollow;
#[cfg(unix)]
pub(crate) mod unix;
#[cfg(all(windows, test))]
pub(crate) mod windows;
