//! This process's memory, open files, threads and CPU time, from `/proc/self`.

use std::fs;
use std::time::Duration;

use crate::{ProcessStats, Unsupported};

// The same signature as on the systems without a backend.
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn process_stats() -> Result<ProcessStats, Unsupported> {
    let read = |file: &str| fs::read_to_string(file).unwrap_or_default();
    let mut stats = stats_of(
        &read("/proc/self/status"),
        &read("/proc/self/stat"),
        rustix::param::clock_ticks_per_second(),
    );
    // Less the one that lists them.
    stats.handles = fs::read_dir("/proc/self/fd")
        .ok()
        .map(|files| (files.count() as u64).saturating_sub(1));
    Ok(stats)
}

/// All but the open files. `ticks` is how many a second has in `stat`.
fn stats_of(status: &str, stat: &str, ticks: u64) -> ProcessStats {
    let number = |name: &str| -> Option<u64> {
        let line = status.lines().find_map(|line| line.strip_prefix(name))?;
        line.strip_prefix(':')?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    let bytes = |name: &str| number(name).map(|kb| kb * 1024);
    // After the program's name, which is in brackets and can hold anything. The first field here is the
    // file's third.
    let fields: Vec<_> = stat
        .rsplit_once(')')
        .map_or("", |(_, rest)| rest)
        .split_whitespace()
        .collect();
    let time = |field: usize| -> Option<Duration> {
        let count: u64 = fields.get(field - 3)?.parse().ok()?;
        Some(Duration::from_millis(count * 1000 / ticks))
    };
    ProcessStats {
        memory: bytes("VmRSS"),
        peak_memory: bytes("VmHWM"),
        private_memory: bytes("RssAnon").map(|anon| anon + bytes("VmSwap").unwrap_or(0)),
        cpu_user: time(14),
        cpu_kernel: time(15),
        threads: number("Threads"),
        ..ProcessStats::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_kernel_writes() {
        let status = "Name:\tapp\nVmHWM:\t    2048 kB\nVmRSS:\t    1024 kB\nRssAnon:\t     512 kB\n\
                      VmSwap:\t       1 kB\nThreads:\t7\n";
        let stat = "42 (an) app) S 1 42 42 0 -1 4194304 10 0 0 0 250 30 0 0 20 0 7 0 100 0 0";
        let s = stats_of(status, stat, 100);
        assert_eq!(
            (s.memory, s.peak_memory),
            (Some(1024 * 1024), Some(2048 * 1024))
        );
        assert_eq!((s.private_memory, s.threads), (Some(513 * 1024), Some(7)));
        assert_eq!(s.cpu_user, Some(Duration::from_millis(2500)));
        assert_eq!(s.cpu_kernel, Some(Duration::from_millis(300)));
        assert_eq!(stats_of("", "", 100), ProcessStats::default());
    }

    #[test]
    fn reads_its_own_process() {
        let s = process_stats().unwrap();
        assert!(s.memory > Some(0) && s.private_memory > Some(0) && s.handles > Some(0));
        assert!(s.peak_memory >= s.memory && s.threads > Some(0), "{s:?}");
        assert!(s.cpu_user.is_some() && s.cpu_kernel.is_some());
    }
}
