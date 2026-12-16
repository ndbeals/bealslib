//! An ordered, time-limited shutdown plan, checked at compile time. See [`stop_plan!`].

mod check;

use std::fmt::Display;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

#[doc(hidden)]
pub use check::{Shape, check};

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
    futures: Vec<StageFuture<'a>>,
}

enum State<'a> {
    Waiting(StageFuture<'a>),
    Running(Pin<Box<tokio::time::Timeout<StageFuture<'a>>>>),
    Done(Outcome),
}

impl<'a> Plan<'a> {
    #[doc(hidden)]
    #[must_use]
    pub fn new(shapes: &'static [Shape], futures: Vec<StageFuture<'a>>) -> Self {
        assert_eq!(shapes.len(), futures.len());
        Self { shapes, futures }
    }

    /// Runs the stages in the calling task: each starts once its `after` and `needs` stages
    /// have ended, and is dropped past its max. A failure, time-out or panic is logged.
    pub async fn run(self) -> Report {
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
                        } else {
                            states[i] = State::Running(Box::pin(tokio::time::timeout(shape.max, f)));
                        }
                        changed = true;
                    }
                    if let State::Running(f) = &mut states[i] {
                        let outcome = match catch_unwind(AssertUnwindSafe(|| f.as_mut().poll(cx))) {
                            Ok(Poll::Pending) => continue,
                            Ok(Poll::Ready(Ok(Ok(())))) => Outcome::Ok,
                            Ok(Poll::Ready(Ok(Err(e)))) => {
                                tracing::warn!(stage = shape.name, error = %e, "shutdown stage failed");
                                Outcome::Failed(e)
                            }
                            Ok(Poll::Ready(Err(_))) => {
                                tracing::warn!(stage = shape.name, max = ?shape.max, "shutdown stage timed out");
                                Outcome::TimedOut
                            }
                            Err(_) => {
                                tracing::warn!(stage = shape.name, "shutdown stage panicked");
                                Outcome::Panicked
                            }
                        };
                        report.stages.push((shape.name, outcome.clone()));
                        states[i] = State::Done(outcome);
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

/// Builds a [`Plan`] whose order and worst case are checked at compile time:
///
/// ```
/// use beals_daemon::plan::{ms, secs};
/// # async fn f() {
/// let stop = beals_daemon::stop_plan! {
///     limit: secs(4);
///     ipc   (ms(1500))                         => async {},
///     hid   (ms(500), after [ipc])             => async {},
///     store (secs(2), after [ipc, hid])        => async { Ok::<(), std::io::Error>(()) },
/// };
/// let report = stop.run().await;
/// # }
/// ```
///
/// `after` stages must have ended in any way; `needs` stages must have ended `Ok`, or this
/// stage is skipped. The build fails if two stages share a name, the stages have a cycle, or
/// the longest chain of max times is over `limit` or [`LOGOFF_LIMIT`]. A misspelt stage name
/// in `after` or `needs` is a compile error at the typo. Max times and `limit` must be
/// constant expressions.
#[macro_export]
macro_rules! stop_plan {
    (
        limit: $limit:expr;
        $(
            $name:ident ( $max:expr $(, after [$($a:ident),* $(,)?])? $(, needs [$($n:ident),* $(,)?])? )
                => $fut:expr
        ),* $(,)?
    ) => {{
        #[allow(non_camel_case_types, dead_code)]
        enum __Stage { $($name),* }
        const __SHAPES: [$crate::plan::Shape; [$(stringify!($name)),*].len()] = [$(
            $crate::plan::Shape {
                name: stringify!($name),
                max: $max,
                after: &[$($(__Stage::$a as usize),*)?],
                needs: &[$($(__Stage::$n as usize),*)?],
            }
        ),*];
        const _: () = $crate::plan::check(&__SHAPES, $limit);
        $crate::plan::Plan::new(&__SHAPES, ::std::vec![$($crate::plan::stage($fut)),*])
    }};
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::{Instant, sleep};

    use super::{Outcome, ms, secs};

    fn names(r: &super::Report) -> Vec<&'static str> {
        r.stages.iter().map(|(n, _)| *n).collect()
    }

    fn outcome(r: &super::Report, name: &str) -> Outcome {
        r.stages.iter().find(|(n, _)| *n == name).unwrap().1.clone()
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
