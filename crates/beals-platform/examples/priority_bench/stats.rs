//! Lateness, percentiles and the rule for telling two settings apart.

use std::time::Duration;

/// xorshift64: enough to scatter samples and shuffle runs. The seed must not be 0.
pub struct Rng(pub u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, limit: Duration) -> Duration {
        Duration::from_micros(self.next() % u64::try_from(limit.as_micros()).unwrap_or(u64::MAX))
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let other = self.next() % (i as u64 + 1);
            items.swap(i, usize::try_from(other).expect("below i"));
        }
    }
}

/// Times in ns: the wake-up was due between `t0` and `t1`, and the thread ran at `t2`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub t0: u64,
    pub t1: u64,
    pub t2: u64,
}

impl Sample {
    /// How late the thread was at least: any time the signaller was held up is not its fault.
    pub fn least(&self) -> u64 {
        self.t2.saturating_sub(self.t1)
    }

    /// And at most.
    pub fn most(&self) -> u64 {
        self.t2.saturating_sub(self.t0)
    }
}

pub const LIMITS: [u64; 4] = [500_000, 1_000_000, 2_000_000, 5_000_000];

/// The value that a share `q` of `sorted` is at or below, if at least 10 samples lie above it.
pub fn percentile(sorted: &[u64], q: f64) -> Option<u64> {
    let rank = (sorted.len() as f64 * q).ceil() as usize;
    (sorted.len() >= rank + 10 && rank > 0).then(|| sorted[rank - 1])
}

fn sorted(samples: &[Sample], of: fn(&Sample) -> u64) -> Vec<u64> {
    let mut all: Vec<_> = samples.iter().map(of).collect();
    all.sort_unstable();
    all
}

fn share_over(sorted: &[u64], limit: u64) -> f64 {
    let within = sorted.partition_point(|&v| v <= limit);
    (sorted.len() - within) as f64 / sorted.len().max(1) as f64
}

/// The figures of one or more runs' samples.
pub struct Figures {
    pub count: usize,
    /// p50, p90, p99 and p99.9 of the most each sample may be late.
    pub percentiles: [Option<u64>; 4],
    pub max: u64,
    /// Shares surely over each of `LIMITS`.
    pub over: [f64; 4],
    /// The share that may or may not be over 1 ms.
    pub unsure: f64,
}

pub fn figures(samples: &[Sample]) -> Figures {
    let least = sorted(samples, Sample::least);
    let most = sorted(samples, Sample::most);
    Figures {
        count: samples.len(),
        percentiles: [0.5, 0.9, 0.99, 0.999].map(|q| percentile(&most, q)),
        max: most.last().copied().unwrap_or(0),
        over: LIMITS.map(|limit| share_over(&least, limit)),
        unsure: share_over(&most, LIMITS[1]) - share_over(&least, LIMITS[1]),
    }
}

/// One run's p99 (ns) and share over 1 ms.
#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub p99: f64,
    pub over_1ms: f64,
}

/// A run by the least and by the most its samples may be late.
pub fn run(samples: &[Sample]) -> Option<[Run; 2]> {
    let of = |of| {
        let all = sorted(samples, of);
        Some(Run {
            p99: percentile(&all, 0.99)? as f64,
            over_1ms: share_over(&all, LIMITS[1]),
        })
    };
    Some([of(Sample::least)?, of(Sample::most)?])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    FirstBetter,
    SecondBetter,
    NoDifference,
    Unclear,
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Two settings differ if every run of one is worse than every run of the other, by at least 0.1 ms at
/// p99 or twice the share over 1 ms (between the middle runs). The rule was set before the first run.
/// It must hold for the least and for the most each sample may be late.
pub fn compare(first: &[[Run; 2]], second: &[[Run; 2]]) -> Verdict {
    if first.len() < 5 || second.len() < 5 {
        return Verdict::Unclear;
    }
    let by = |i: usize| {
        let pick = |runs: &[[Run; 2]], of: fn(&Run) -> f64| -> Vec<f64> {
            runs.iter().map(|r| of(&r[i])).collect()
        };
        let p99 = |r: &Run| r.p99;
        let over = |r: &Run| r.over_1ms;
        let all_below = |a: &[f64], b: &[f64]| {
            a.iter().copied().fold(f64::MIN, f64::max) < b.iter().copied().fold(f64::MAX, f64::min)
        };
        // Whether `a` is better than `b`.
        let better = |a: &[[Run; 2]], b: &[[Run; 2]]| {
            let (a99, b99) = (pick(a, p99), pick(b, p99));
            let (a1, b1) = (pick(a, over), pick(b, over));
            (all_below(&a99, &b99) && median(b99) - median(a99) >= 100_000.0)
                || (all_below(&a1, &b1) && median(b1) >= 2.0 * median(a1))
        };
        let apart = |of: fn(&Run) -> f64| {
            let (a, b) = (pick(first, of), pick(second, of));
            all_below(&a, &b) || all_below(&b, &a)
        };
        match (better(first, second), better(second, first)) {
            (true, false) => Verdict::FirstBetter,
            (false, true) => Verdict::SecondBetter,
            (false, false) if !apart(p99) && !apart(over) => Verdict::NoDifference,
            _ => Verdict::Unclear,
        }
    };
    if by(0) == by(1) {
        by(0)
    } else {
        Verdict::Unclear
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_percentile_needs_ten_samples_above_it() {
        let all: Vec<u64> = (1..=1000).collect();
        assert_eq!(percentile(&all, 0.99), Some(990));
        assert_eq!(percentile(&all[..999], 0.99), None);
        assert_eq!(percentile(&all, 0.999), None);
        assert_eq!(percentile(&[], 0.5), None);
    }

    #[test]
    fn a_held_up_signaller_makes_a_sample_unsure() {
        let late = Sample {
            t0: 0,
            t1: 0,
            t2: 3_000_000,
        };
        let held_up = Sample {
            t1: 2_900_000,
            ..late
        };
        let f = figures(&[late, held_up]);
        assert_eq!((f.over[1], f.unsure), (0.5, 0.5));
        // The waiter can run before the signaller comes back.
        let early = Sample {
            t0: 5,
            t1: 9,
            t2: 7,
        };
        assert_eq!((early.least(), early.most()), (0, 2));
    }

    fn runs(p99: [u32; 5], over: [f64; 5]) -> Vec<[Run; 2]> {
        p99.iter()
            .zip(over)
            .map(|(&us, over_1ms)| {
                [Run {
                    p99: f64::from(us) * 1000.0,
                    over_1ms,
                }; 2]
            })
            .collect()
    }

    #[test]
    fn settings_differ_only_if_all_runs_do() {
        let none = [0.0; 5];
        let quick = runs([10, 11, 12, 13, 14], none);
        assert_eq!(compare(&quick, &quick), Verdict::NoDifference);
        let slow = runs([200, 300, 400, 500, 600], none);
        assert_eq!(compare(&quick, &slow), Verdict::FirstBetter);
        assert_eq!(compare(&slow, &quick), Verdict::SecondBetter);
        // One run as quick as the others, and a difference too small to matter.
        let mixed = runs([12, 300, 400, 500, 600], none);
        assert_eq!(compare(&quick, &mixed), Verdict::NoDifference);
        let near = runs([20, 21, 22, 23, 24], none);
        assert_eq!(compare(&quick, &near), Verdict::Unclear);
        // By the share over 1 ms alone.
        let often = runs([10, 11, 12, 13, 14], [0.01, 0.02, 0.02, 0.03, 0.04]);
        assert_eq!(compare(&quick, &often), Verdict::FirstBetter);
        assert_eq!(compare(&quick[..4], &slow), Verdict::Unclear);
    }

    #[test]
    fn a_shuffle_keeps_every_item() {
        let mut items: Vec<_> = (0..50).collect();
        Rng(3).shuffle(&mut items);
        assert_ne!(items, (0..50).collect::<Vec<_>>());
        items.sort_unstable();
        assert_eq!(items, (0..50).collect::<Vec<_>>());
    }
}
