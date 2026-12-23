//! Process and thread priority, for apps that must react in time even at 100% CPU.

use crate::Report;
#[cfg(windows)]
use crate::platform::windows::priority as os;

/// Whether the OS may hold an urgent thread back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    /// Held back now and then so other work gets a share: a thread that spins can't take a whole
    /// core, but on a busy CPU the thread can be some milliseconds late. On Windows, MMCSS.
    Throttled,
    /// Never held back, so it is the quickest on a busy CPU. Only for threads that mostly wait: one that
    /// spins can take a whole core. On Windows, `TIME_CRITICAL` in the process's class.
    Unthrottled,
}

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
/// Needs no admin rights. If the OS refuses [`Urgency::Throttled`], the thread gets
/// [`Urgency::Unthrottled`], with a warning. Windows only so far, like [`raise_process`].
#[must_use]
pub fn make_thread_urgent(urgency: Urgency) -> Report {
    #[cfg(windows)]
    return os::make_thread_urgent(urgency);
    #[cfg(not(windows))]
    return unsupported(urgency);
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
        for report in [
            super::raise_process(16 << 20),
            super::make_thread_urgent(super::Urgency::Throttled),
            super::make_thread_urgent(super::Urgency::Unthrottled),
        ] {
            assert_eq!(report.warnings, ["not supported on this OS"]);
            assert!(report.notes.is_empty());
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_throttled_thread_reports_what_it_got() {
        let report = std::thread::spawn(|| make_thread_urgent(Urgency::Throttled))
            .join()
            .unwrap();
        let named = report.notes.iter().any(|n| n.contains("MMCSS"))
            || report.warnings.iter().any(|w| w.contains("TIME_CRITICAL"));
        assert!(named, "{report:?}");
    }

    #[cfg(windows)]
    #[test]
    fn an_unthrottled_thread_is_time_critical() {
        let (report, time_critical) = std::thread::spawn(|| {
            let report = make_thread_urgent(Urgency::Unthrottled);
            (report, os::is_time_critical())
        })
        .join()
        .unwrap();
        assert!(time_critical, "{report:?}");
        assert!(report.warnings.is_empty(), "{report:?}");
        assert_eq!(report.notes, ["thread priority: TIME_CRITICAL"]);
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
