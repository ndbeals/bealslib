# beals-timer

High-resolution async timers for Tokio that leave the system's timer tick rate alone, for loops where
`tokio::time::sleep` is too coarse (its waits are rounded to 1 ms, and on Windows to the 15.6 ms tick).

```rust
use std::time::{Duration, Instant};

# #[tokio::main(flavor = "current_thread")]
# async fn main() {
let mut timer = beals_timer::Timer::new(); // one OS timer, reused by every wait
let mut deadline = Instant::now();
for _ in 0..3 {
    deadline += Duration::from_millis(5);
    timer.sleep_until(deadline).await; // no drift: each deadline counts from the last one
}
beals_timer::sleep(Duration::from_millis(2)).await; // one-shot
# }
```

- Dropping a `sleep` before it ends stops the OS timer; the `Timer` can be used again.
- `Timer::new` falls back to `tokio::time::sleep` if the OS gives no timer (Windows before 10 1803, no
  file descriptors left); `try_new` returns the error, and `is_native` says which one you have. A wait
  whose OS timer fails halfway ends on Tokio's clock too, never early.
- Make and use a `Timer` inside a Tokio runtime with `enable_all` (or `enable_io` and `enable_time`), as
  `#[tokio::main]` has. On Linux and macOS making one panics without it.

| OS | uses |
|---|---|
| Windows | a high-resolution waitable timer and a threadpool wait, so no `timeBeginPeriod` |
| Linux | `timerfd` on the monotonic clock |
| macOS | a `kqueue` timer with `NOTE_CRITICAL`, which the system delays the least to save power. Built and linted, but its tests have not been run on a Mac |
| others | `tokio::time::sleep` |

## Tests with a paused clock

These timers run on real time, so Tokio's paused clock (`#[tokio::test(start_paused = true)]`,
`tokio::time::pause`) doesn't move them. Worse, Tokio takes a task that waits on one for idle and jumps
its own clock ahead, so a `tokio::time::timeout` around the wait ends at once. Code tested that way should
use `tokio::time::sleep` and `tokio::time::Instant` under its own `#[cfg(test)]`.
