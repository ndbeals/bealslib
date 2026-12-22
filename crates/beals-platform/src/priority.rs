//! Process and thread priority, for apps that must react in time even at 100% CPU.

use crate::Report;
#[cfg(windows)]
use crate::platform::windows::priority as os;

/// Raises the whole process and the calling thread, so call it on the main thread, once. Failures
/// are warnings in the report: a slower app still works. `min_memory` bytes are kept in RAM, so
/// the first use after a long idle doesn't wait for the disk. Windows only so far: elsewhere it does
/// nothing, and the report has a warning that says so.
#[must_use]
pub fn raise_process(min_memory: usize) -> Report {
    #[cfg(windows)]
    return os::raise_process(min_memory);
    #[cfg(not(windows))]
    return unsupported(min_memory);
}

/// Runs the current thread ahead of almost everything else, for threads that must react in time.
/// MMCSS puts it in the real-time range without admin rights, and throttles it if it ever spins;
/// if MMCSS refuses, it gets the top priority of the process's class. Windows only so far, like
/// [`raise_process`].
#[must_use]
pub fn make_thread_urgent() -> Report {
    #[cfg(windows)]
    return os::make_thread_urgent();
    #[cfg(not(windows))]
    return unsupported(());
}

#[cfg(not(windows))]
fn unsupported<T>(_: T) -> Report {
    Report {
        warnings: vec!["not supported on this OS".into()],
        notes: vec![],
    }
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use super::{os, *};

    #[cfg(not(windows))]
    #[test]
    fn priority_is_unsupported_here() {
        for report in [super::raise_process(16 << 20), super::make_thread_urgent()] {
            assert_eq!(report.warnings, ["not supported on this OS"]);
            assert!(report.notes.is_empty());
        }
    }

    #[cfg(windows)]
    #[test]
    fn an_urgent_thread_reports_what_it_got() {
        let report = std::thread::spawn(make_thread_urgent).join().unwrap();
        let named = report.notes.iter().any(|n| n.contains("MMCSS"))
            || report.warnings.iter().any(|w| w.contains("TIME_CRITICAL"));
        assert!(named, "{report:?}");
    }

    /// Raises only the test process's own priority.
    #[cfg(windows)]
    #[test]
    #[ignore = "live: raises this test process's priority"]
    fn live_priority_raises_this_process() {
        let report = raise_process(16 << 20);
        assert!(os::is_high_priority(), "{report:?}");
    }
}
