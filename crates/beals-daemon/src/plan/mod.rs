//! An ordered, time-limited shutdown plan, checked at compile time. See [`stop_plan!`].

mod check;

use std::fmt::Display;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use tokio::time::Instant;

#[doc(hidden)]
pub use check::{Shape, check, until};

/// The longest a plan may take: Windows ends a process this long after logoff (the same on
/// every OS, so all builds agree).
pub const LOGOFF_LIMIT: Duration = Duration::from_millis(4500);

#[must_use]
pub const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[must_use]
pub const fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// What a stage's future ended with: `Err` holds the error's text.
pub type StageResult = Result<(), String>;

/// A stage's output: `()` or `Result<(), E: Display>`.
pub trait IntoStageResult {
    /// Converts the output into a [`StageResult`].
    ///
    /// # Errors
    ///
    /// Returns `Err` with the error's text when the output is an `Err`; `()` never fails.
    fn into_stage_result(self) -> StageResult;
}

impl IntoStageResult for () {
    fn into_stage_result(self) -> StageResult {
        Ok(())
    }
}

impl<E: Display> IntoStageResult for Result<(), E> {
    fn into_stage_result(self) -> StageResult {
        self.map_err(|e| e.to_string())
    }
}

type StageFuture<'a> = Pin<Box<dyn Future<Output = StageResult> + 'a>>;

/// Boxes a stage's future. Used by `stop_plan!`.
#[doc(hidden)]
pub fn stage<'a, F>(f: F) -> StageFuture<'a>
where
    F: Future + 'a,
    F::Output: IntoStageResult,
{
    Box::pin(async move { f.await.into_stage_result() })
}

/// What a stage did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Failed(String),
    TimedOut,
    Panicked,
    /// A `needs` stage did not end `Ok`.
    Skipped,
}

/// Each stage's outcome, in the order they ended.
#[derive(Debug)]
pub struct Report {
    pub stages: Vec<(&'static str, Outcome)>,
}

/// A checked plan, built by [`stop_plan!`].
pub struct Plan<'a> {
    shapes: &'static [Shape],
    limit: Duration,
    futures: Vec<StageFuture<'a>>,
}

enum State<'a> {
    Waiting(StageFuture<'a>),
    /// With the time it was given.
    Running(Duration, Pin<Box<tokio::time::Timeout<StageFuture<'a>>>>),
    Done(Outcome),
}

impl<'a> Plan<'a> {
    #[doc(hidden)]
    #[must_use]
    pub fn new(shapes: &'static [Shape], limit: Duration, futures: Vec<StageFuture<'a>>) -> Self {
        assert_eq!(shapes.len(), futures.len());
        Self {
            shapes,
            limit,
            futures,
        }
    }

    /// Runs the stages in the calling task: each starts once its `after` and `needs` stages
    /// have ended, and is dropped past its max (or later, for `until` and `rest_of_limit`: once
    /// that point or the limit has passed since this was first polled). A failure, time-out or
    /// panic is logged.
    pub async fn run(self) -> Report {
        let start = Instant::now();
        let limit = self.limit.min(LOGOFF_LIMIT);
        let shapes = self.shapes;
        let mut states: Vec<State<'a>> = self.futures.into_iter().map(State::Waiting).collect();
        let mut report = Report {
            stages: Vec::with_capacity(shapes.len()),
        };
        poll_fn(|cx| {
            let mut changed = true;
            while changed {
                changed = false;
                for i in 0..states.len() {
                    let shape = &shapes[i];
                    let ended = |d: &usize| matches!(states[*d], State::Done(_));
                    if matches!(states[i], State::Waiting(_))
                        && shape.after.iter().all(ended)
                        && shape.needs.iter().all(ended)
                    {
                        let skip = shape
                            .needs
                            .iter()
                            .any(|d| !matches!(states[*d], State::Done(Outcome::Ok)));
                        let State::Waiting(f) = std::mem::replace(&mut states[i], State::Done(Outcome::Skipped))
                        else {
                            unreachable!()
                        };
                        if skip {
                            tracing::warn!(stage = shape.name, "shutdown stage skipped: a stage it needs did not succeed");
                            report.stages.push((shape.name, Outcome::Skipped));
                            discard(shape.name, f);
                        } else {
                            // The check keeps every `until` within the limit, and each end too.
                            let until = if shape.rest { Some(limit) } else { shape.until };
                            let left = until.unwrap_or_default().saturating_sub(start.elapsed());
                            let max = shape.max.max(left);
                            // With no time at all, the future is still polled once.
                            states[i] = State::Running(max, Box::pin(tokio::time::timeout(max, f)));
                        }
                        changed = true;
                    }
                    if let State::Running(max, f) = &mut states[i] {
                        let outcome = match catch_unwind(AssertUnwindSafe(|| f.as_mut().poll(cx))) {
                            Ok(Poll::Pending) => continue,
                            Ok(Poll::Ready(Ok(Ok(())))) => Outcome::Ok,
                            Ok(Poll::Ready(Ok(Err(e)))) => {
                                tracing::warn!(stage = shape.name, error = %e, "shutdown stage failed");
                                Outcome::Failed(e)
                            }
                            Ok(Poll::Ready(Err(_))) => {
                                tracing::warn!(stage = shape.name, ?max, "shutdown stage timed out");
                                Outcome::TimedOut
                            }
                            Err(_) => {
                                tracing::warn!(stage = shape.name, "shutdown stage panicked");
                                Outcome::Panicked
                            }
                        };
                        report.stages.push((shape.name, outcome.clone()));
                        discard(shape.name, std::mem::replace(&mut states[i], State::Done(outcome)));
                        changed = true;
                    }
                }
            }
            if states.iter().all(|s| matches!(s, State::Done(_))) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        report
    }
}

/// Drops what is left of a stage. A panic in that is logged and doesn't end the plan.
fn discard<T>(stage: &str, left: T) {
    if catch_unwind(AssertUnwindSafe(|| drop(left))).is_err() {
        tracing::warn!(stage, "shutdown stage panicked as it was dropped");
    }
}

/// Builds a [`Plan`] whose order and worst case are checked at compile time:
///
/// ```
/// use beals_daemon::plan::{ms, secs};
/// # async fn f() {
/// let stop = beals_daemon::stop_plan! {
///     limit: secs(4);
///     ipc   (ms(1500))                         => async {},
///     hid   (ms(500), after [ipc])             => async {},
///     store (secs(2), rest_of_limit, after [ipc, hid]) => async { Ok::<(), std::io::Error>(()) },
/// };
/// let report = stop.run().await;
/// # }
/// ```
///
/// `after` stages must have ended in any way; `needs` stages must have ended `Ok`, or this
/// stage is skipped. Stages that don't wait for each other run side by side.
///
/// `rest_of_limit` (right after the max time) lets a stage run until `limit` has passed since
/// the plan started, so it also gets whatever the stages before it left. Its max time is then
/// what it's sure to get. Any number of stages can have it, but none can come after one that does.
///
/// `until` (in the same place) is for a stage that others come after. It lets the stage run until
/// that long after the plan's start, so stages in a row can share one point:
///
/// ```
/// # use beals_daemon::plan::{ms, secs};
/// let stop = beals_daemon::stop_plan! {
///     limit: secs(4);
///     ipc     (ms(1500))                              => async {},
///     devices (ms(500), until secs(2), after [ipc])   => async {},
///     overlay (ms(0),   until secs(2), after [devices]) => async {},
///     store   (secs(2), rest_of_limit, after [overlay]) => async {},
/// };
/// # drop(stop);
/// ```
///
/// Here `devices` has 2 s if `ipc` ends at once, and 500 ms if it takes all its time. `overlay` has
/// what `devices` leaves. With `ms(0)` that can be nothing: it's then polled once, so work that's
/// done already is `Ok`. In the worst case a stage ends at its `until`, or at its max time after the
/// stages before it if that's later, and the stages after it count from there.
///
/// The build fails if two stages share a name, the stages have a cycle, the longest chain is over
/// `limit` or [`LOGOFF_LIMIT`], a stage comes after a `rest_of_limit` one, or an `until` is past
/// one of those limits or beside `rest_of_limit`. A misspelt stage name
/// in `after` or `needs` is a compile error at the typo. Max times and `limit` must be
/// constant expressions.
#[macro_export]
macro_rules! stop_plan {
    (
        limit: $limit:expr;
        $(
            $name:ident ( $max:expr $(, until $until:expr)? $(, rest_of_limit $($rest:lifetime)? $(, until $rest_until:expr)?)? $(, after [$($a:ident),* $(,)?])? $(, needs [$($n:ident),* $(,)?])? )
                => $fut:expr
        ),* $(,)?
    ) => {{
        #[allow(non_camel_case_types, dead_code)]
        enum __Stage { $($name),* }
        const __SHAPES: [$crate::plan::Shape; [$(stringify!($name)),*].len()] = [$(
            $crate::plan::Shape {
                name: stringify!($name),
                max: $max,
                // One item if `rest_of_limit` is there. A repetition needs a variable to count, so
                // `$rest` is one that never matches anything.
                rest: !<[&[&str]]>::is_empty(&[$(&[$(stringify!($rest))?])?]),
                // Two places, so that either order beside `rest_of_limit` gets the check's message.
                until: $crate::plan::until(&[$($until)? $($($rest_until)?)?]),
                after: &[$($(__Stage::$a as usize),*)?],
                needs: &[$($(__Stage::$n as usize),*)?],
            }
        ),*];
        const _: () = $crate::plan::check(&__SHAPES, $limit);
        $crate::plan::Plan::new(&__SHAPES, $limit, ::std::vec![$($crate::plan::stage($fut)),*])
    }};
}

#[cfg(test)]
mod tests {
    use std::future::pending;
    use std::time::Duration;

    use tokio::time::{Instant, sleep};

    use super::{LOGOFF_LIMIT, Outcome, ms, secs};

    fn names(r: &super::Report) -> Vec<&'static str> {
        r.stages.iter().map(|(n, _)| *n).collect()
    }

    fn outcome(r: &super::Report, name: &str) -> Outcome {
        r.stages.iter().find(|(n, _)| *n == name).unwrap().1.clone()
    }

    /// The two limits are the same number in two crates; only a comment tied them.
    #[cfg(windows)]
    #[test]
    fn logoff_limit_equals_the_platform_ending_hold_limit() {
        assert_eq!(LOGOFF_LIMIT, beals_platform::ENDING_HOLD_LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn after_runs_even_when_its_predecessor_failed() {
        let report = stop_plan! {
            limit: secs(4);
            a (ms(100)) => async { Err::<(), _>("boom") },
            b (ms(100), after [a]) => async {},
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "a"), Outcome::Failed("boom".into()));
        assert_eq!(outcome(&report, "b"), Outcome::Ok);
    }

    #[tokio::test(start_paused = true)]
    async fn needs_is_skipped_when_its_dependency_timed_out() {
        let report = stop_plan! {
            limit: secs(4);
            a (ms(100)) => sleep(ms(1000)),
            b (ms(100), needs [a]) => async {},
            c (ms(100), needs [b]) => async {},
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "a"), Outcome::TimedOut);
        assert_eq!(outcome(&report, "b"), Outcome::Skipped);
        assert_eq!(outcome(&report, "c"), Outcome::Skipped);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stage_past_its_max_is_abandoned_and_others_continue() {
        let start = Instant::now();
        let report = stop_plan! {
            limit: secs(4);
            slow (ms(200)) => sleep(secs(60)),
            other (ms(500)) => sleep(ms(300)),
            later (ms(500), after [slow]) => async {},
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "slow"), Outcome::TimedOut);
        assert_eq!(outcome(&report, "other"), Outcome::Ok);
        assert_eq!(outcome(&report, "later"), Outcome::Ok);
        assert!(
            start.elapsed() < Duration::from_millis(400),
            "{:?}",
            start.elapsed()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_panicking_stage_does_not_stop_the_others() {
        let report = stop_plan! {
            limit: secs(4);
            bad (ms(100)) => async {
                assert!(!std::hint::black_box(true), "stage panic");
            },
            good (ms(100)) => async {},
            next (ms(100), after [bad]) => async {},
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "bad"), Outcome::Panicked);
        assert_eq!(outcome(&report, "good"), Outcome::Ok);
        assert_eq!(outcome(&report, "next"), Outcome::Ok);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stage_that_panics_as_it_is_dropped_does_not_stop_the_others() {
        struct Bad;
        impl Drop for Bad {
            fn drop(&mut self) {
                panic!("in drop");
            }
        }
        let bad = Bad;
        let report = stop_plan! {
            limit: secs(4);
            slow (ms(100)) => async { let _bad = Bad; pending::<()>().await },
            skipped (ms(100), needs [slow]) => async { drop(bad) },
            next (ms(100), after [slow, skipped]) => async {},
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "slow"), Outcome::TimedOut);
        assert_eq!(outcome(&report, "skipped"), Outcome::Skipped);
        assert_eq!(outcome(&report, "next"), Outcome::Ok);
    }

    #[tokio::test(start_paused = true)]
    async fn unordered_stages_run_concurrently() {
        let start = Instant::now();
        let report = stop_plan! {
            limit: secs(4);
            a (ms(500)) => sleep(ms(400)),
            b (ms(500)) => sleep(ms(400)),
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "a"), Outcome::Ok);
        assert_eq!(outcome(&report, "b"), Outcome::Ok);
        assert_eq!(start.elapsed(), Duration::from_millis(400));
    }

    #[tokio::test(start_paused = true)]
    async fn rest_of_limit_takes_the_time_an_early_stage_left() {
        let report = stop_plan! {
            limit: secs(4);
            ipc     (ms(1500)) => sleep(ms(100)),
            devices (ms(2500), rest_of_limit, after [ipc]) => sleep(ms(3800)),
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "devices"), Outcome::Ok);
    }

    #[tokio::test(start_paused = true)]
    async fn parallel_rest_of_limit_stages_all_run_to_the_limit() {
        for ipc in [ms(100), secs(60)] {
            let start = Instant::now();
            let report = stop_plan! {
                limit: secs(4);
                ipc     (ms(1500)) => sleep(ipc),
                devices (ms(2500), rest_of_limit, after [ipc]) => pending::<()>(),
                store   (ms(500), rest_of_limit, after [ipc]) => pending::<()>(),
                alone   (ms(500), rest_of_limit) => pending::<()>(),
            }
            .run()
            .await;
            for name in ["devices", "store", "alone"] {
                assert_eq!(outcome(&report, name), Outcome::TimedOut, "{name}");
            }
            assert_eq!(start.elapsed(), secs(4), "ipc takes {ipc:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn rest_of_limit_never_passes_the_logoff_limit() {
        let start = Instant::now();
        let report = stop_plan! {
            limit: secs(10);
            devices (ms(500), rest_of_limit) => pending::<()>(),
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "devices"), Outcome::TimedOut);
        assert_eq!(start.elapsed(), LOGOFF_LIMIT);
    }

    /// The plan in the docs. `ipc` and `devices` are how long those stages take.
    async fn stop_with_until(ipc: Duration, devices: Duration) -> (super::Report, Vec<Duration>) {
        let start = Instant::now();
        let ended = std::cell::RefCell::new(Vec::new());
        let end = || ended.borrow_mut().push(start.elapsed());
        let report = stop_plan! {
            limit: secs(4);
            ipc     (ms(1500))                                => async { sleep(ipc).await; },
            devices (ms(500), until secs(2), after [ipc])     => async { end(); sleep(devices).await; },
            overlay (ms(0), until secs(2), after [devices])   => async { end(); },
            audio   (ms(0), until secs(2), after [overlay])   => pending::<()>(),
            store   (secs(2), rest_of_limit, after [audio])   => async { end(); sleep(ms(1999)).await; },
        }
        .run()
        .await;
        (report, ended.into_inner())
    }

    #[tokio::test(start_paused = true)]
    async fn until_takes_the_time_an_early_stage_left() {
        let (report, starts) = stop_with_until(ms(0), ms(1900)).await;
        assert_eq!(outcome(&report, "devices"), Outcome::Ok);
        assert_eq!(outcome(&report, "overlay"), Outcome::Ok);
        // `audio` hangs, and is dropped at the shared point.
        assert_eq!(outcome(&report, "audio"), Outcome::TimedOut);
        assert_eq!(starts, [ms(0), ms(1900), secs(2)]);
        assert_eq!(outcome(&report, "store"), Outcome::Ok);
    }

    #[tokio::test(start_paused = true)]
    async fn until_never_gives_less_than_the_stages_own_time() {
        // `ipc` uses all its time: 500 ms are left, and they are enough.
        let (report, _) = stop_with_until(secs(60), ms(499)).await;
        assert_eq!(outcome(&report, "ipc"), Outcome::TimedOut);
        assert_eq!(outcome(&report, "devices"), Outcome::Ok);

        // The point has passed when `late` starts, so it has its own time.
        let start = Instant::now();
        let report = stop_plan! {
            limit: secs(4);
            first (secs(2)) => pending::<()>(),
            late  (ms(500), until secs(1), after [first]) => pending::<()>(),
        }
        .run()
        .await;
        assert_eq!(outcome(&report, "late"), Outcome::TimedOut);
        assert_eq!(start.elapsed(), ms(2500));
    }

    #[tokio::test(start_paused = true)]
    async fn a_stage_that_hangs_until_its_point_leaves_the_next_its_time() {
        let (report, starts) = stop_with_until(ms(0), secs(60)).await;
        assert_eq!(outcome(&report, "devices"), Outcome::TimedOut);
        // No time is left for these, but they are polled: what is done already is `Ok`.
        assert_eq!(outcome(&report, "overlay"), Outcome::Ok);
        assert_eq!(outcome(&report, "audio"), Outcome::TimedOut);
        assert_eq!(starts, [ms(0), secs(2), secs(2)]);
        assert_eq!(outcome(&report, "store"), Outcome::Ok);
    }

    #[tokio::test(start_paused = true)]
    async fn pcpanel_plan_compiles() {
        const SHUTDOWN_LIMIT: Duration = secs(4);
        struct Store;
        impl Store {
            fn save() -> impl Future<Output = Result<(), std::io::Error>> {
                std::future::ready(Ok(()))
            }
        }
        let server = sleep(ms(50));
        let hid_off = async {};
        let audio_off = async {};
        let stop = stop_plan! {
            limit: SHUTDOWN_LIMIT;
            ipc   (ms(1500))                         => server,
            hid   (ms(500), after [ipc])             => hid_off,
            audio (ms(300), after [ipc])             => audio_off,
            store (secs(2), after [ipc, hid, audio]) => Store::save(),
        };
        let report = stop.run().await;
        assert_eq!(names(&report), ["ipc", "hid", "audio", "store"]);
        assert!(
            report.stages.iter().all(|(_, o)| *o == Outcome::Ok),
            "{report:?}"
        );
    }
}
