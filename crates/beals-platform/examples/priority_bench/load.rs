//! The load, in a process of its own. It ends when its input closes. In case that goes wrong, each thread
//! also checks a time limit and the parent itself, at least once a millisecond: a watchdog could starve.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::hint::black_box;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Barrier, mpsc};
use std::time::{Duration, Instant};

use crate::os;
use crate::spec::{Level, Load};

const BURST: Duration = Duration::from_millis(5);
const BURST_EVERY: Duration = Duration::from_millis(20);
const MIB: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Spin,
    Burst,
    Memory,
    Disk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Worker {
    /// `None`: any.
    cpu: Option<usize>,
    level: Level,
    work: Work,
}

/// The threads of `load` on a PC with `cpus` logical CPUs.
fn workers(load: Load, cpus: usize) -> Vec<Worker> {
    let on = |cpus: std::ops::Range<usize>, level, work| {
        cpus.map(move |cpu| Worker {
            cpu: Some(cpu),
            level,
            work,
        })
    };
    let spin = |cpus| on(cpus, Level::Normal, Work::Spin);
    // Two logical CPUs stay free of load at 15 or above, so that the desktop keeps working.
    let most = |level| {
        let free = cpus.saturating_sub(2);
        on(0..free, level, Work::Spin)
            .chain(spin(free..cpus))
            .collect()
    };
    // The last one is the signaller's: it couldn't signal during a burst, and so would miss the waits.
    let bursts = |level| on(0..cpus - 1, level, Work::Burst).collect();
    match load {
        Load::Idle | Load::OwnBusy => vec![],
        // Every other one: a whole core each on a CPU with two threads per core.
        Load::Half => spin(0..cpus).step_by(2).collect(),
        Load::Full | Load::OwnBusyFull => spin(0..cpus).collect(),
        Load::Double => spin(0..cpus).chain(spin(0..cpus)).collect(),
        Load::Memory => on(0..cpus, Level::Normal, Work::Memory).collect(),
        Load::Disk => {
            let disk = Worker {
                cpu: None,
                level: Level::Normal,
                work: Work::Disk,
            };
            spin(0..cpus).chain([disk]).collect()
        }
        Load::P15 => most(Level::TimeCritical),
        Load::Games => most(Level::Games),
        Load::ProAudio => most(Level::ProAudioCritical),
        Load::P15Burst => bursts(Level::TimeCritical),
        Load::GamesBurst => bursts(Level::Games),
        Load::ProAudioBurst => bursts(Level::ProAudioCritical),
    }
}

/// Runs `load` until the input closes, for `limit` at most. Prints `ready` once every thread is set up,
/// and at the end the CPU time used and the priorities the threads saw themselves run at.
pub fn main(load: Load, limit: Duration, parent: u32) -> io::Result<()> {
    let parent = os::open_process(parent)?;
    static STOP: AtomicBool = AtomicBool::new(false);
    let (ready, is_ready) = mpsc::channel();
    std::thread::spawn(move || {
        // It waits nearly all the time, and must not starve: nor before it has its priority.
        os::pin(os::last_cpu());
        let _ = ready.send(os::apply(Level::TimeCritical));
        let _ = io::stdin().read_to_end(&mut vec![]);
        STOP.store(true, Ordering::Relaxed);
    });
    is_ready
        .recv()
        .map_err(io::Error::other)?
        .map_err(io::Error::other)?;
    let workers = workers(load, std::thread::available_parallelism()?.get());
    let start = Barrier::new(workers.len() + 1);
    std::thread::scope(|s| {
        let threads: Vec<_> = workers
            .iter()
            .map(|worker| {
                let (start, parent) = (&start, &parent);
                s.spawn(move || {
                    if let Some(cpu) = worker.cpu {
                        os::pin(cpu);
                    }
                    let applied = os::apply(worker.level);
                    // Set up first: the threads would hold each other up otherwise.
                    start.wait();
                    applied?;
                    let end = Instant::now() + limit;
                    work(worker.work, || {
                        !STOP.load(Ordering::Relaxed)
                            && Instant::now() < end
                            && !os::is_signalled(parent)
                    })
                    .map_err(|e| e.to_string())
                })
            })
            .collect();
        println!("ready");
        io::stdout().flush()?;
        start.wait();
        let mut cpu = Duration::ZERO;
        let mut seen = BTreeMap::new();
        for thread in threads {
            let (used, priorities) = thread
                .join()
                .expect("a load thread panicked")
                .map_err(io::Error::other)?;
            cpu += used;
            for (priority, times) in priorities {
                *seen.entry(priority).or_insert(0) += times;
            }
        }
        println!("cpu_s={:.1} priorities={seen:?}", cpu.as_secs_f64());
        Ok(())
    })
}

type Used = (Duration, BTreeMap<i32, u64>);

/// Works while `on` says so, which it asks at least once a millisecond while it runs.
fn work(work: Work, on: impl Fn() -> bool) -> io::Result<Used> {
    let mut seen = BTreeMap::new();
    let mut memory = vec![1u8; if work == Work::Memory { 64 * MIB } else { 0 }];
    let mut file = (work == Work::Disk).then(temp_file).transpose()?;
    let block = vec![7u8; MIB];
    let began = Instant::now();
    let mut turn = 0;
    while on() {
        match work {
            Work::Spin => spin_for(Duration::from_micros(200)),
            Work::Burst => {
                let phase = began.elapsed().as_nanos() % BURST_EVERY.as_nanos();
                let phase = Duration::from_nanos(u64::try_from(phase).unwrap_or(0));
                if phase < BURST {
                    spin_for(Duration::from_micros(200));
                } else {
                    std::thread::sleep(BURST_EVERY - phase);
                }
            }
            Work::Memory => {
                let at = turn % 64 * MIB;
                for byte in memory[at..at + MIB].iter_mut().step_by(64) {
                    *byte = black_box(*byte).wrapping_add(1);
                }
            }
            Work::Disk => {
                let file = file.as_mut().expect("opened above");
                if turn % 64 == 0 {
                    file.seek(SeekFrom::Start(0))?;
                }
                file.write_all(&block)?;
                file.sync_data()?;
                // At most 20 MB/s, to spare the disk.
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        turn += 1;
        *seen.entry(os::own_priorities().1).or_insert(0) += 1;
    }
    Ok((os::own_cpu_time(), seen))
}

pub fn spin_for(time: Duration) {
    let start = Instant::now();
    while start.elapsed() < time {
        std::hint::spin_loop();
    }
}

/// A file in the temp folder that Windows deletes when it closes, also if this process is killed.
fn temp_file() -> io::Result<std::fs::File> {
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let name = format!("beals-priority-bench-{}.tmp", std::process::id());
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(std::env::temp_dir().join(name))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn steady_load_at_15_or_above_leaves_two_cpus() {
        for &load in Load::ALL {
            let steady = workers(load, 12)
                .iter()
                .filter(|w| w.level != Level::Normal && w.work != Work::Burst)
                .count();
            assert!(steady <= 10, "{load:?}");
            // And none is on the signaller's CPU.
            let last = workers(load, 12).into_iter().filter(|w| w.cpu == Some(11));
            assert!(
                last.into_iter().all(|w| w.level == Level::Normal),
                "{load:?}"
            );
        }
    }

    #[test]
    fn work_ends_when_told_and_asks_often() {
        for kind in [Work::Spin, Work::Burst, Work::Memory] {
            let asked = Cell::new(0);
            let began = Instant::now();
            work(kind, || {
                asked.set(asked.get() + 1);
                began.elapsed() < Duration::from_millis(45)
            })
            .unwrap();
            assert!(began.elapsed() < Duration::from_secs(2), "{kind:?}");
            assert!(asked.get() > 5, "{kind:?}: {}", asked.get());
        }
    }

    #[test]
    fn the_disk_load_leaves_no_file() {
        let path =
            std::env::temp_dir().join(format!("beals-priority-bench-{}.tmp", std::process::id()));
        let turns = Cell::new(0);
        work(Work::Disk, || turns.replace(turns.get() + 1) < 2).unwrap();
        assert!(!path.exists());
    }
}
