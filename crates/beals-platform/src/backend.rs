//! The backend chosen for each kind of query and watch. The first of a kind's backends is kept for
//! the life of the process once it has worked. A fallback, or no backend at all, may come from a
//! passing failure, so the next watch probes again.

use std::sync::{Mutex, PoisonError};

use crate::Unsupported;

/// A backend's name and its probe: `Ok`, or why it can't run here.
pub(crate) type Probe<'a> = (&'static str, &'a dyn Fn() -> Result<(), String>);

/// One kind's latest choice: the first working backend, or why none worked.
pub(crate) struct Choice(Mutex<Option<Chosen>>);

struct Chosen {
    result: Result<&'static str, Unsupported>,
    /// It is the first of the kind's backends, so it is kept.
    keep: bool,
}

/// Each kind's choice, by the chosen backend's name.
pub(crate) static FOCUS: Choice = Choice::new();
pub(crate) static SESSION: Choice = Choice::new();
pub(crate) static WINDOWS: Choice = Choice::new();

impl Choice {
    pub(crate) const fn new() -> Self {
        Choice(Mutex::new(None))
    }

    /// The latest choice; waits for a probe that is running.
    fn latest(&self) -> Option<Result<&'static str, Unsupported>> {
        let chosen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        chosen.as_ref().map(|chosen| chosen.result.clone())
    }

    /// Runs `probes` in order and returns the name of the first that works, or `Unsupported` naming
    /// each probe and why it failed. Once the first probe has worked, later calls return it without probing.
    #[cfg_attr(
        not(any(test, all(windows, any(feature = "session", feature = "windows-list")))),
        expect(dead_code, reason = "only the Windows watches call it")
    )]
    pub(crate) fn get_or_probe(&self, probes: &[Probe<'_>]) -> Result<&'static str, Unsupported> {
        let mut chosen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Chosen { result, keep: true }) = &*chosen {
            return result.clone();
        }
        let mut tried = Vec::new();
        let working = probes.iter().find_map(|(name, probe)| {
            probe()
                .map_err(|why| tried.push((*name, why)))
                .ok()
                .map(|()| *name)
        });
        let keep = tried.is_empty();
        let result = working.ok_or(Unsupported { tried });
        *chosen = Some(Chosen {
            result: result.clone(),
            keep,
        });
        result
    }
}

/// The backend last chosen for each kind, or why none was; `None` until that kind is first used.
/// A watch started before that may run on another: see `Watch::backend`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backends {
    pub focus: Option<Result<&'static str, Unsupported>>,
    pub session: Option<Result<&'static str, Unsupported>>,
    pub windows: Option<Result<&'static str, Unsupported>>,
}

/// The backend chosen for each kind so far, for logs.
pub fn backends() -> Backends {
    Backends {
        focus: FOCUS.latest(),
        session: SESSION.latest(),
        windows: WINDOWS.latest(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn the_choice_probes_once() {
        let choice = Choice::new();
        let runs = Cell::new(0);
        let probe = || {
            runs.set(runs.get() + 1);
            Ok(())
        };
        assert_eq!(choice.get_or_probe(&[("a", &probe)]), Ok("a"));
        assert_eq!(choice.get_or_probe(&[("a", &probe)]), Ok("a"));
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn the_choice_takes_the_first_working_backend() {
        let choice = Choice::new();
        let c_ran = Cell::new(false);
        let c = || {
            c_ran.set(true);
            Ok(())
        };
        let got = choice.get_or_probe(&[
            ("a", &|| Err("no a".to_string())),
            ("b", &|| Ok(())),
            ("c", &c),
        ]);
        assert_eq!(got, Ok("b"));
        assert!(!c_ran.get());
    }

    /// A hook that failed once may work the next time; a working one isn't probed again.
    #[test]
    fn a_fallback_gives_way_to_the_first_backend() {
        let choice = Choice::new();
        let runs = Cell::new(0);
        let hook = || {
            runs.set(runs.get() + 1);
            if runs.get() == 1 {
                Err("not yet".to_string())
            } else {
                Ok(())
            }
        };
        let pick = || choice.get_or_probe(&[("hook", &hook), ("poll", &|| Ok(()))]);
        assert_eq!(pick(), Ok("poll"));
        assert_eq!(pick(), Ok("hook"));
        assert_eq!(pick(), Ok("hook"));
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn no_working_backend_names_each_one() {
        let choice = Choice::new();
        let got = choice.get_or_probe(&[
            ("a", &|| Err("why a".to_string())),
            ("b", &|| Err("why b".to_string())),
        ]);
        assert_eq!(
            got.unwrap_err().tried,
            [("a", "why a".to_string()), ("b", "why b".to_string())]
        );
    }
}
