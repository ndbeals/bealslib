//! An object kept between calls although the server behind it can go: when to make it again. No OS code,
//! so it is tested everywhere.

use std::time::{Duration, Instant};

/// How long to do without the object after it couldn't be made, or a new one was dead too.
const RETRY: Duration = Duration::from_secs(2);

/// An object made on first use, made again once its server has gone.
pub(crate) struct Kept<T> {
    held: Option<T>,
    /// Not made again before this.
    retry_at: Option<Instant>,
}

impl<T> Kept<T> {
    pub(crate) fn new() -> Kept<T> {
        Kept {
            held: None,
            retry_at: None,
        }
    }

    /// What `call` gets from the object, or `None` if there is no object or the call fails.
    /// `call` fails with an `HRESULT`. If that says the server is gone, the object is made again and
    /// asked once more; after any other failure it stays.
    pub(crate) fn ask<R>(
        &mut self,
        now: Instant,
        mut make: impl FnMut() -> Option<T>,
        call: impl Fn(&T) -> Result<R, i32>,
    ) -> Option<R> {
        for _ in 0..2 {
            if self.held.is_none() {
                if self.retry_at.is_some_and(|at| now < at) {
                    return None;
                }
                self.held = make();
            }
            let Some(held) = &self.held else { break };
            match call(held) {
                Ok(value) => return Some(value),
                Err(code) if server_gone(code) => self.held = None,
                Err(_) => return None,
            }
        }
        self.retry_at = Some(now + RETRY);
        None
    }
}

/// Whether a failed COM call's `HRESULT` means that the server behind the object has gone, so every
/// later call would fail too. A call about a closed window fails with another
/// (`TYPE_E_ELEMENTNOTFOUND`), and so does one to a server that is only busy.
pub(crate) fn server_gone(code: i32) -> bool {
    matches!(
        code.cast_unsigned(),
        0x8007_06BA // RPC_S_SERVER_UNAVAILABLE
        | 0x8007_06BE // RPC_S_CALL_FAILED
        | 0x8007_06BF // RPC_S_CALL_FAILED_DNE
        | 0x8001_0007 // RPC_E_SERVER_DIED
        | 0x8001_0012 // RPC_E_SERVER_DIED_DNE
        | 0x8001_0108 // RPC_E_DISCONNECTED
        | 0x8004_01FD // CO_E_OBJNOTCONNECTED
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const GONE: i32 = 0x8001_0108_u32.cast_signed();
    const CLOSED_WINDOW: i32 = 0x8002_802B_u32.cast_signed();

    #[test]
    fn only_a_lost_server_means_the_object_is_dead() {
        for code in [
            0x8007_06BA_u32,
            0x8007_06BE,
            0x8007_06BF,
            0x8001_0007,
            0x8001_0012,
            0x8001_0108,
            0x8004_01FD,
        ] {
            assert!(server_gone(code.cast_signed()), "{code:#x}");
        }
        for code in [
            0_u32,
            0x8002_802B, // TYPE_E_ELEMENTNOTFOUND: a closed window
            0x8000_4005, // E_FAIL
            0x8007_0057, // E_INVALIDARG
            0x8007_0005, // E_ACCESSDENIED
            0x8001_0001, // RPC_E_CALL_REJECTED: busy
            0x8001_010E, // RPC_E_WRONG_THREAD
        ] {
            assert!(!server_gone(code.cast_signed()), "{code:#x}");
        }
    }

    /// Objects are numbered as they are made.
    struct Server {
        made: Cell<u32>,
        up: Cell<bool>,
    }

    impl Server {
        fn ask(
            &self,
            kept: &mut Kept<u32>,
            now: Instant,
            reply: fn(u32) -> Result<u32, i32>,
        ) -> Option<u32> {
            let make = || {
                self.made.set(self.made.get() + 1);
                self.up.get().then(|| self.made.get())
            };
            kept.ask(now, make, |object| reply(*object))
        }
    }

    fn server() -> (Server, Kept<u32>, Instant) {
        let server = Server {
            made: Cell::new(0),
            up: Cell::new(true),
        };
        (server, Kept::new(), Instant::now())
    }

    #[test]
    fn one_object_serves_every_call_and_a_closed_window_keeps_it() {
        let (server, mut kept, now) = server();
        assert_eq!(server.ask(&mut kept, now, Ok), Some(1));
        for _ in 0..3 {
            assert_eq!(server.ask(&mut kept, now, |_| Err(CLOSED_WINDOW)), None);
        }
        assert_eq!(server.ask(&mut kept, now, Ok), Some(1));
        assert_eq!(server.made.get(), 1);
    }

    #[test]
    fn a_dead_object_is_made_again_and_asked_once_more() {
        let (server, mut kept, now) = server();
        assert_eq!(server.ask(&mut kept, now, Ok), Some(1));
        let first_is_dead = |object| if object == 1 { Err(GONE) } else { Ok(object) };
        assert_eq!(server.ask(&mut kept, now, first_is_dead), Some(2));
        assert_eq!(server.ask(&mut kept, now, Ok), Some(2));
        assert_eq!(server.made.get(), 2);
    }

    #[test]
    fn a_server_that_stays_away_is_not_tried_on_every_call() {
        let (server, mut kept, now) = server();
        assert_eq!(server.ask(&mut kept, now, Ok), Some(1));
        // The new object is dead too: one retry, then a pause.
        for _ in 0..3 {
            assert_eq!(server.ask(&mut kept, now, |_| Err(GONE)), None);
        }
        assert_eq!(server.made.get(), 2);

        // Not available at all: tried once per pause.
        server.up.set(false);
        let later = now + RETRY;
        for _ in 0..3 {
            assert_eq!(server.ask(&mut kept, later, Ok), None);
        }
        assert_eq!(server.made.get(), 3);
        server.up.set(true);
        assert_eq!(server.ask(&mut kept, later + RETRY, Ok), Some(4));
    }
}
