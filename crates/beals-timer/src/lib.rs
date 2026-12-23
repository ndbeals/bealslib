//! High-resolution async timers that leave the system's timer tick rate alone.
#![doc = include_str!("../README.md")]

use std::io;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod imp {
    use std::io;
    use std::time::Duration;

    /// Never made: `new` always fails here.
    pub(crate) enum NativeTimer {}

    impl NativeTimer {
        pub(crate) fn new() -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub(crate) async fn sleep_for(&mut self, _duration: Duration) -> io::Result<()> {
            match *self {}
        }
    }
}

/// The longest wait: a century. Keeps `Duration::MAX` within what every OS timer can count.
const MAX_SLEEP: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);

/// A reusable high-resolution async timer handle.
///
/// Reusing one `Timer` across sequential waits avoids repeated OS handle creation and teardown.
/// Dropping an in-flight `sleep` / `sleep_until` future cancels the armed OS timer immediately,
/// leaving the `Timer` safe to reuse.
pub struct Timer {
    inner: Option<imp::NativeTimer>,
}

impl Timer {
    /// Creates a timer backed by the OS's high-resolution timer API, returning an error if the OS
    /// refuses to allocate one (e.g. pre-Windows 10 1803 or fd exhaustion).
    ///
    /// # Panics
    ///
    /// On Linux and macOS, outside a Tokio runtime with I/O enabled.
    pub fn try_new() -> io::Result<Timer> {
        Ok(Timer {
            inner: Some(imp::NativeTimer::new()?),
        })
    }

    /// Creates a timer backed by the OS's high-resolution timer API, falling back to
    /// `tokio::time::sleep` if the OS handle cannot be created.
    ///
    /// # Panics
    ///
    /// On Linux and macOS, outside a Tokio runtime with I/O enabled.
    pub fn new() -> Timer {
        Timer {
            inner: imp::NativeTimer::new().ok(),
        }
    }

    /// Whether this timer is using the native OS high-resolution backend rather than the fallback.
    pub fn is_native(&self) -> bool {
        self.inner.is_some()
    }

    /// Waits for `duration`. Zero durations return immediately without arming the OS timer.
    pub async fn sleep(&mut self, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        let duration = duration.min(MAX_SLEEP);
        let start = Instant::now();
        if let Some(native) = &mut self.inner
            && native.sleep_for(duration).await.is_ok()
        {
            return;
        }
        // No OS timer, or it failed: wait out what is left.
        tokio::time::sleep(duration.saturating_sub(start.elapsed())).await;
    }

    /// Waits until `deadline` (using [`std::time::Instant`]). Deadlines already in the past return
    /// immediately.
    pub async fn sleep_until(&mut self, deadline: Instant) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        self.sleep(remaining).await;
    }
}

impl Default for Timer {
    fn default() -> Self {
        Self::new()
    }
}

/// One-shot high-resolution sleep for `duration`. For loops or repeating waits, reuse a [`Timer`].
pub async fn sleep(duration: Duration) {
    if duration.is_zero() {
        return;
    }
    Timer::new().sleep(duration).await;
}

/// One-shot high-resolution sleep until `deadline`. For loops or repeating waits, reuse a [`Timer`].
pub async fn sleep_until(deadline: Instant) {
    let remaining = deadline.saturating_duration_since(Instant::now());
    sleep(remaining).await;
}

#[cfg(test)]
mod tests {
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Wake, Waker};

    use super::*;

    #[tokio::test]
    async fn native_backend_is_available_on_supported_os() {
        let timer = Timer::try_new().expect("native high-res timer");
        assert!(timer.is_native());
    }

    #[tokio::test]
    async fn zero_and_past_deadlines_return_immediately() {
        let mut timer = Timer::new();
        let start = Instant::now();
        timer.sleep(Duration::ZERO).await;
        timer.sleep_until(start).await;
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[tokio::test]
    async fn short_sleeps_beat_the_coarse_windows_tick() {
        let mut timer = Timer::try_new().unwrap();
        // Ends just after a tick if the waits are rounded to ticks, so each wait below then takes 15.6 ms.
        timer.sleep(Duration::from_millis(5)).await;
        let mut best = Duration::MAX;
        for _ in 0..10 {
            let start = Instant::now();
            timer.sleep(Duration::from_millis(5)).await;
            best = best.min(start.elapsed());
        }
        // The best of ten, so that a busy machine doesn't fail it.
        assert!(best >= Duration::from_micros(4500), "woke early: {best:?}");
        assert!(best < Duration::from_millis(12), "rounded up: {best:?}");
    }

    #[tokio::test]
    async fn timer_futures_are_send_for_tokio_spawn() {
        tokio::spawn(async {
            let mut timer = Timer::new();
            timer.sleep(Duration::from_millis(2)).await;
            sleep(Duration::from_millis(2)).await;
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn cancelling_mid_wait_is_immediate_and_timer_stays_reusable() {
        let mut timer = Timer::try_new().unwrap();
        let start = Instant::now();
        tokio::select! {
            biased;
            () = tokio::time::sleep(Duration::from_millis(20)) => {}
            // The longest wait there is: it must not overflow into a short one.
            () = timer.sleep(Duration::MAX) => panic!("fired early"),
        }
        timer.sleep(Duration::from_millis(10)).await;
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(29), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    }

    #[tokio::test]
    async fn an_expiry_nobody_saw_does_not_end_the_next_wait() {
        let mut timer = Timer::try_new().unwrap();
        tokio::select! {
            biased;
            () = timer.sleep(Duration::from_millis(5)) => panic!("ended on its first poll"),
            () = std::future::ready(()) => std::thread::sleep(Duration::from_millis(30)),
        }
        let start = Instant::now();
        timer.sleep(Duration::from_millis(30)).await;
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(29), "{elapsed:?}");
    }

    #[tokio::test]
    async fn a_leaked_sleep_does_not_disturb_the_next_one() {
        let mut timer = Timer::try_new().unwrap();
        let mut leaked = Box::pin(timer.sleep(Duration::from_millis(10)));
        tokio::select! {
            biased;
            () = &mut leaked => panic!("ended on its first poll"),
            () = std::future::ready(()) => {}
        }
        std::mem::forget(leaked);
        let start = Instant::now();
        tokio::time::timeout(
            Duration::from_secs(5),
            timer.sleep(Duration::from_millis(40)),
        )
        .await
        .expect("the wait hangs");
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(39), "{elapsed:?}");
    }

    /// Polls its future inside `wake`, as some executors do.
    struct PollInWake {
        future: Mutex<Option<Pin<Box<dyn Future<Output = ()> + Send>>>>,
        done: tokio::sync::Semaphore,
    }

    impl Wake for PollInWake {
        fn wake(self: Arc<Self>) {
            let waker = Waker::from(self.clone());
            let mut future = self.future.lock().unwrap();
            if let Some(running) = future.as_mut()
                && running
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_ready()
            {
                *future = None;
                self.done.add_permits(1);
            }
        }
    }

    #[tokio::test]
    async fn a_waker_may_finish_the_sleep_and_drop_the_timer() {
        let mut timer = Timer::try_new().unwrap();
        let task = Arc::new(PollInWake {
            future: Mutex::new(Some(Box::pin(async move {
                timer.sleep(Duration::from_millis(5)).await;
            }))),
            done: tokio::sync::Semaphore::new(0),
        });
        task.clone().wake(); // the first poll
        let done = tokio::time::timeout(Duration::from_secs(5), task.done.acquire()).await;
        assert!(done.is_ok(), "deadlock");
    }
}
