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

/// Reads [`TRACEPARENT`] and removes it, so nothing this process starts inherits it. Later calls do
/// nothing and give `None`, so no call after `main!`'s can touch the environment.
///
/// # Safety
/// On Unix, the first call must run while no other thread exists.
#[allow(unsafe_code)]
unsafe fn take_traceparent() -> Option<String> {
    static TAKEN: AtomicBool = AtomicBool::new(false);
    if TAKEN.swap(true, Ordering::Relaxed) {
        return None;
    }
    let value = std::env::var(TRACEPARENT).ok();
    // SAFETY: this is the process's first call, so the caller promises that no other thread exists
    // on Unix; Windows synchronises environment access itself. It is needed so that no process
    // started later inherits this process's parent trace.
    #[allow(clippy::disallowed_methods)]
    unsafe {
        std::env::remove_var(TRACEPARENT);
    }
    value
}

/// For [`main!`](crate::main), the only caller.
///
/// # Safety
/// On Unix, the first call must run while no other thread exists.
#[doc(hidden)]
#[must_use]
#[allow(unsafe_code)]
pub unsafe fn __take_parent() -> Parent {
    // SAFETY: the caller makes the same promise.
    Parent(unsafe { take_traceparent() })
}

/// Writes a binary's `main`: it takes [`TRACEPARENT`](crate::TRACEPARENT) out of the environment,
/// then calls `run(parent)`, a `fn(Parent) -> ExitCode`. Nothing may run before that, so every
/// binary uses this instead of writing its own `main`. Use it at the root of a binary only, where
/// the `main` it writes is the one the process starts in: in a module or a function it doesn't
/// compile.
///
/// ```compile_fail,E0425
/// mod inner {
///     use beals_telemetry::Parent;
///     use std::process::ExitCode;
///
///     beals_telemetry::main!(run);
///
///     fn run(_: Parent) -> ExitCode {
///         ExitCode::SUCCESS
///     }
/// }
///
/// fn main() {}
/// ```
///
/// ```compile_fail,E0425
/// use beals_telemetry::Parent;
/// use std::process::ExitCode;
///
/// fn run(_: Parent) -> ExitCode {
///     ExitCode::SUCCESS
/// }
///
/// fn main() {
///     beals_telemetry::main!(run);
/// }
/// ```
#[macro_export]
// The caller's crate is meant: the macro has to be at its root.
#[allow(clippy::crate_in_macro_def)]
macro_rules! main {
    ($run:path) => {
        // `crate::` finds this only at the root, so anywhere else its name is in the error.
        fn beals_telemetry_main_must_be_used_at_the_crate_root() {}
        const _: fn() = crate::beals_telemetry_main_must_be_used_at_the_crate_root;

        fn main() -> ::std::process::ExitCode {
            // SAFETY: the first statement of the process's `main`, so no other thread exists yet.
            let parent = unsafe { $crate::__take_parent() };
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
