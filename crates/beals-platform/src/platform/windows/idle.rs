//! Idle time: the ticks since the last keyboard or mouse input.
#![allow(unsafe_code)]

use std::io;
use std::time::Duration;

use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

use super::size_u32;
use crate::Unsupported;

/// The time between two tick counts. They wrap after 49.7 days, so the difference wraps too.
fn since(now: u32, last: u32) -> Duration {
    Duration::from_millis(u64::from(now.wrapping_sub(last)))
}

pub(crate) fn idle_time() -> Result<Duration, Unsupported> {
    last_input_age().map_err(|e| Unsupported {
        tried: vec![("GetLastInputInfo", e.to_string())],
    })
}

fn last_input_age() -> io::Result<Duration> {
    let mut info = LASTINPUTINFO {
        cbSize: size_u32::<LASTINPUTINFO>(),
        dwTime: 0,
    };
    // SAFETY: `info` is valid and its `cbSize` is set, as the call requires.
    if !unsafe { GetLastInputInfo(&raw mut info) }.as_bool() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a plain query.
    let now = unsafe { GetTickCount() };
    Ok(since(now, info.dwTime))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::since;

    #[test]
    fn idle_is_the_ticks_since_the_last_input() {
        assert_eq!(since(5_000, 2_000), Duration::from_secs(3));
        // GetTickCount wraps after 49.7 days: 1 s before the wrap to 1 s after is 2 s.
        assert_eq!(since(1_000, u32::MAX - 999), Duration::from_secs(2));
    }
}
