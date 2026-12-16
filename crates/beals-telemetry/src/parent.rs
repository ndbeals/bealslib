//! The parent trace a process was started with, and the `main` that takes it.

use std::sync::atomic::{AtomicBool, Ordering};

/// The environment variable a parent process passes its trace in (the `OTel` environment carrier).
pub const TRACEPARENT: &str = "TRACEPARENT";

/// The trace the process was started in, if its parent passed one.
pub struct Parent(Option<String>);

impl Parent {
    /// No parent: the process starts its own trace.
    #[must_use]
    pub const fn none() -> Parent {
        Parent(None)
    }

    /// The W3C `traceparent` the parent passed.
    #[must_use]
    pub fn traceparent(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

/// Reads [`TRACEPARENT`] and removes it, so nothing this process starts inherits it. Only
/// [`main!`](crate::main) calls it: on Unix the first call must run before any other thread exists.
/// Later calls do nothing and give `None`, so no call after `main!`'s can touch the environment.
#[doc(hidden)]
pub fn take_traceparent() -> Option<String> {
    static TAKEN: AtomicBool = AtomicBool::new(false);
    if TAKEN.swap(true, Ordering::Relaxed) {
        return None;
    }
    let value = std::env::var(TRACEPARENT).ok();
    // SAFETY: this is the process's first call, which `main!` makes as the first thing in `main`,
    // before any thread exists. Windows synchronises environment access anyway; on Unix that
    // ordering is what makes it sound. It is needed so that no process started later inherits this
    // process's parent trace.
    #[allow(unsafe_code, clippy::disallowed_methods)]
    unsafe {
        std::env::remove_var(TRACEPARENT);
    }
    value
}

/// For [`main!`](crate::main).
#[doc(hidden)]
#[must_use]
pub fn __take_parent() -> Parent {
    Parent(take_traceparent())
}

/// Writes a binary's `main`: it takes [`TRACEPARENT`](crate::TRACEPARENT) out of the environment,
/// then calls `run(parent)`, a `fn(Parent) -> ExitCode`. Nothing may run before that, so every
/// binary uses this instead of writing its own `main`.
#[macro_export]
macro_rules! main {
    ($run:path) => {
        fn main() -> ::std::process::ExitCode {
            let parent = $crate::__take_parent();
            $run(parent)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_gives_back_its_value() {
        let value = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
        assert_eq!(Parent(Some(value.into())).traceparent(), Some(value));
        assert_eq!(Parent::none().traceparent(), None);
    }
}
