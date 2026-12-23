//! The threads under test and how late they are.

use std::os::windows::io::OwnedHandle;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::load::spin_for;
use crate::os;
use crate::spec::{Kind, Level};
use crate::stats::{Rng, Sample};

/// Gaps between samples: at random, so that they can't line up with a period of the scheduler. The
/// range is the supposed MMCSS period (10 ms), so that every part of it is hit equally.
const SHORTEST_GAP: Duration = Duration::from_micros(500);
const GAP_RANGE: Duration = Duration::from_millis(10);

/// Windows waits at most 1 s for a low-level hook, and then goes on without it.
const HOOK_LIMIT: Duration = Duration::from_millis(1500);

fn gap(rng: &mut Rng) -> Duration {
    SHORTEST_GAP + rng.below(GAP_RANGE)
}

/// Waits for `time` to the microsecond. Windows ends a sleep on its timer tick, every 0.5 to 1 ms, and
/// MMCSS follows that tick too: signals sent on it would hit only a few moments of its cycle.
fn wait_exactly(time: Duration) {
    let until = Instant::now() + time;
    // More than a late sleep takes.
    sleep(time.saturating_sub(Duration::from_millis(2)));
    spin_for(until.saturating_duration_since(Instant::now()));
}

/// Delays a test adds, to check who gets the blame.
#[derive(Clone, Copy, Default)]
struct Delays {
    before: Duration,
    during: Duration,
    waiter: Duration,
}

fn delay(time: Duration) {
    if !time.is_zero() {
        sleep(time);
    }
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).expect("a run is short")
}

/// `Instant` is `QueryPerformanceCounter` on Windows.
#[derive(Clone, Copy)]
struct Clock(Instant);

impl Clock {
    fn now(self) -> u64 {
        nanos(self.0.elapsed())
    }
}

/// `GetThreadPriority` and the current priority, after the setting and at the end.
pub type Priorities = [(i32, i32); 2];

pub struct Measured {
    pub priorities: Priorities,
    /// From the signal, or the time due, until the thread ran; for `Kind::Send`, until `SendInput` returned.
    pub samples: Vec<Sample>,
    /// For `Kind::Send`: the calls alone.
    pub calls: Vec<Sample>,
}

/// Filled before the run, so that no page fault comes later.
struct Samples {
    all: Vec<Sample>,
    used: usize,
}

impl Samples {
    fn enough_for(time: Duration) -> Samples {
        let most = time.as_micros() / SHORTEST_GAP.as_micros() + 2;
        let empty = Sample {
            t0: 1,
            t1: 1,
            t2: 1,
        };
        Samples {
            all: vec![empty; usize::try_from(most).expect("a run is short")],
            used: 0,
        }
    }

    fn push(&mut self, sample: Sample) {
        self.all[self.used] = sample;
        self.used += 1;
    }

    fn done(mut self, priorities: Priorities) -> Measured {
        self.all.truncate(self.used);
        Measured {
            priorities,
            samples: self.all,
            calls: vec![],
        }
    }
}

fn apply(level: Level) {
    os::apply(level).expect("Windows refused the setting");
}

/// The thread to measure.
#[derive(Clone, Copy)]
pub struct Target {
    pub level: Level,
    /// Keep it off the signaller's CPU.
    pub avoid_last_cpu: bool,
}

impl Target {
    fn apply(self) {
        if self.avoid_last_cpu {
            os::avoid_last_cpu();
        }
        apply(self.level);
    }
}

/// Measures `kind` on `target`, for `time` from when `start` opens. All threads are set up
/// before that, so the load can't hold up the setup. The last sample may take longer than `time`.
pub fn measure(kind: Kind, target: Target, time: Duration, start: &Barrier, seed: u64) -> Measured {
    let clock = Clock(Instant::now());
    let mut rng = Rng(seed);
    match kind {
        Kind::Event | Kind::Message | Kind::Hook | Kind::Send => {
            pair(kind, target, time, start, rng, Delays::default())
        }
        Kind::Timer => {
            let timer = os::high_resolution_timer().expect("a timer");
            alone(target, time, start, move || {
                let after = gap(&mut rng);
                let t0 = clock.now();
                os::arm(&timer, after);
                let t1 = clock.now();
                os::wait(&timer);
                let t2 = clock.now();
                // Due somewhere between these two.
                Sample {
                    t0: t0 + nanos(after),
                    t1: t1 + nanos(after),
                    t2,
                }
            })
        }
    }
}

/// Takes samples with `one` on `target`.
fn alone(
    target: Target,
    time: Duration,
    start: &Barrier,
    mut one: impl FnMut() -> Sample + Send,
) -> Measured {
    let mut samples = Samples::enough_for(time);
    std::thread::scope(|s| {
        s.spawn(move || {
            target.apply();
            let before = os::own_priorities();
            start.wait();
            let end = Instant::now() + time;
            while Instant::now() < end {
                samples.push(one());
            }
            samples.done([before, os::own_priorities()])
        })
        .join()
        .expect("the measured thread panicked")
    })
}

/// What the signaller and the waiter share.
struct Shared {
    clock: Clock,
    signal: OwnedHandle,
    /// The waiter has written `woke`.
    ack: OwnedHandle,
    woke: AtomicU64,
    /// When the waiter called `SendInput`.
    called: AtomicU64,
    stop: AtomicBool,
}

impl Shared {
    fn stamp(&self) {
        self.woke.store(self.clock.now(), Ordering::Release);
        os::set(&self.ack);
    }
}

/// The waiter `target`, and a signaller that stamps the time on both sides of its signal. One that
/// starts late only moves both stamps. One that is interrupted between them makes them differ, so
/// that the sample's lateness is a range (`Sample`).
fn pair(
    kind: Kind,
    target: Target,
    time: Duration,
    start: &Barrier,
    mut rng: Rng,
    delays: Delays,
) -> Measured {
    let mut samples = Samples::enough_for(time);
    let mut calls = Samples::enough_for(time);
    let shared = Arc::new(Shared {
        clock: Clock(Instant::now()),
        signal: os::event().expect("an event"),
        ack: os::event().expect("an event"),
        woke: AtomicU64::new(0),
        called: AtomicU64::new(0),
        stop: AtomicBool::new(false),
    });
    let (ready, is_ready) = mpsc::channel();
    let waiter = {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || -> Priorities {
            os::make_queue();
            target.apply();
            let before = os::own_priorities();
            let _hook = (kind == Kind::Hook).then(|| {
                let shared = Arc::clone(&shared);
                os::Hook::install(move || shared.stamp()).expect("a keyboard hook")
            });
            let _ = ready.send(os::thread_id());
            loop {
                if matches!(kind, Kind::Event | Kind::Send) {
                    os::wait(&shared.signal);
                } else {
                    os::next_post();
                }
                if shared.stop.load(Ordering::Acquire) {
                    return [before, os::own_priorities()];
                }
                delay(delays.waiter);
                if kind == Kind::Send {
                    shared.called.store(shared.clock.now(), Ordering::Release);
                    os::send_harmless_input();
                }
                shared.stamp();
            }
        })
    };
    let id = is_ready.recv().expect("the waiter starts");
    let wake = || {
        if matches!(kind, Kind::Event | Kind::Send) {
            os::set(&shared.signal);
        } else {
            os::post(id);
        }
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            os::pin(os::last_cpu());
            apply(Level::TimeCritical);
            start.wait();
            let end = Instant::now() + time;
            while Instant::now() < end {
                wait_exactly(gap(&mut rng));
                delay(delays.before);
                if kind == Kind::Hook {
                    // The answer to an input that was given up on may have come since.
                    os::is_signalled(&shared.ack);
                }
                let t0 = shared.clock.now();
                delay(delays.during);
                if kind == Kind::Hook {
                    os::send_harmless_input();
                } else {
                    wake();
                }
                let t1 = shared.clock.now();
                let t2 = if kind != Kind::Hook {
                    os::wait(&shared.ack);
                    shared.woke.load(Ordering::Acquire)
                } else if os::wait_at_most(&shared.ack, HOOK_LIMIT) {
                    shared.woke.load(Ordering::Acquire)
                } else {
                    // Windows left the hook out. Counted as this late, so that the worst cases show.
                    shared.clock.now()
                };
                if kind == Kind::Send {
                    let called = shared.called.load(Ordering::Acquire);
                    calls.push(Sample {
                        t0: called,
                        t1: called,
                        t2,
                    });
                }
                // `SendInput` returns after the hook ran, so its end says nothing about its start.
                let t1 = if kind == Kind::Hook { t0 } else { t1 };
                samples.push(Sample { t0, t1, t2 });
            }
            shared.stop.store(true, Ordering::Release);
            wake();
        });
    });
    calls.all.truncate(calls.used);
    Measured {
        calls: calls.all,
        ..samples.done(waiter.join().expect("the waiter panicked"))
    }
}

/// The current priority of a thread with `level` over time.
pub struct Trace {
    pub priorities: Priorities,
    /// From when (ns) it had which priority; `UNSEEN` where the sampler was late.
    pub changes: Vec<(u64, i32)>,
    pub time: u64,
    /// The CPU time the thread used, and over how long.
    pub cpu: Duration,
    pub cpu_over: Duration,
}

pub const UNSEEN: i32 = -1;
/// A longer time between two looks counts as unseen.
const LONGEST_LOOK: u64 = 500_000;

/// Two threads wait for `start`: the traced one and the sampler.
pub fn trace(level: Level, spin: bool, time: Duration, start: &Arc<Barrier>, seed: u64) -> Trace {
    let gate = Arc::clone(start);
    let target = std::thread::spawn(move || {
        apply(level);
        let before = os::own_priorities();
        gate.wait();
        let (used, began) = (os::own_cpu_time(), Instant::now());
        let mut rng = Rng(seed);
        while began.elapsed() < time {
            if spin {
                spin_for(Duration::from_micros(100));
            } else {
                sleep(gap(&mut rng));
            }
        }
        let used = os::own_cpu_time() - used;
        ([before, os::own_priorities()], used, began.elapsed())
    });
    let mut changes = Vec::with_capacity(1 << 16);
    let mut last = 0;
    std::thread::scope(|s| {
        s.spawn(|| {
            apply(Level::TimeCritical);
            start.wait();
            let clock = Clock(Instant::now());
            while clock.0.elapsed() < time {
                let priority = os::current_priority(&target).expect("our own thread");
                let now = clock.now();
                if now - last > LONGEST_LOOK {
                    changes.push((last, UNSEEN));
                }
                last = now;
                if changes.last().is_none_or(|&(_, before)| before != priority) {
                    changes.push((now, priority));
                }
                spin_for(Duration::from_micros(20));
            }
        });
    });
    let (priorities, cpu, cpu_over) = target.join().expect("the traced thread panicked");
    Trace {
        priorities,
        changes,
        time: last,
        cpu,
        cpu_over,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Target = Target {
        level: Level::Normal,
        avoid_last_cpu: false,
    };
    const DELAY: Duration = Duration::from_millis(5);

    /// The middle sample's lateness, at least and at most, in ns.
    fn middle(kind: Kind, delays: Delays) -> (u64, u64) {
        let time = Duration::from_millis(300);
        let samples = pair(kind, NORMAL, time, &Barrier::new(1), Rng(7), delays).samples;
        assert!(samples.len() > 5);
        let middle = |of: fn(&Sample) -> u64| {
            let mut all: Vec<_> = samples.iter().map(of).collect();
            all.sort_unstable();
            all[all.len() / 2]
        };
        (middle(Sample::least), middle(Sample::most))
    }

    #[test]
    fn only_a_late_waiter_counts_as_late() {
        let late = nanos(DELAY);
        for kind in [Kind::Event, Kind::Message] {
            let (_, most) = middle(
                kind,
                Delays {
                    before: DELAY,
                    ..Delays::default()
                },
            );
            assert!(most < late, "{kind:?}, before the signal: {most}");
            let (least, most) = middle(
                kind,
                Delays {
                    during: DELAY,
                    ..Delays::default()
                },
            );
            assert!(
                least < late && most >= late,
                "{kind:?}, during: {least} {most}"
            );
            let (least, _) = middle(
                kind,
                Delays {
                    waiter: DELAY,
                    ..Delays::default()
                },
            );
            assert!(least >= late * 9 / 10, "{kind:?}, in the waiter: {least}");
        }
    }

    #[test]
    fn a_timer_is_measured_from_its_due_time() {
        let time = Duration::from_millis(200);
        let samples = measure(Kind::Timer, NORMAL, time, &Barrier::new(1), 7).samples;
        assert!(samples.len() > 5);
        // Set for 5.5 ms on average: counted from when it was set, the middle would be over that.
        let mut all: Vec<_> = samples.iter().map(Sample::most).collect();
        all.sort_unstable();
        assert!(all[all.len() / 2] < 4_000_000, "{all:?}");
    }

    #[test]
    fn a_trace_sees_the_thread_s_priority() {
        let time = Duration::from_millis(50);
        let trace = trace(
            Level::TimeCritical,
            false,
            time,
            &Arc::new(Barrier::new(2)),
            7,
        );
        assert!(
            trace.changes.iter().any(|&(_, p)| p == 15),
            "{:?}",
            trace.changes
        );
    }
}
