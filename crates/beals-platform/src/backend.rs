//! The backend chosen for each kind of query and watch. One that works is kept for the life of the
//! process if it is the first of its kind, or if those before it can never work here. Otherwise the
//! earlier ones may have failed in passing, so the next watch probes again.

use std::sync::{Mutex, PoisonError};

use crate::Unsupported;

/// Why a backend can't run here.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code, reason = "not every OS's backends fail in both ways")]
pub(crate) enum Failed {
    /// It may work the next time.
    Now(String),
    /// Not in this process: the compositor lacks the protocol, say.
    ForGood(String),
}

impl Failed {
    pub(crate) fn why(self) -> String {
        match self {
            Failed::Now(why) | Failed::ForGood(why) => why,
        }
    }
}

/// A backend's name and its probe.
pub(crate) type Probe<'a> = (&'static str, &'a dyn Fn() -> Result<(), Failed>);

/// One kind's latest choice: the first working backend, or why none worked.
pub(crate) struct Choice(Mutex<Option<Chosen>>);

struct Chosen {
    result: Result<&'static str, Unsupported>,
    /// No earlier backend can work later, so it is kept.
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
    /// each probe and why it failed. A choice that is kept (see the module docs) is returned without probing.
    #[cfg_attr(
        not(any(
            test,
            all(
                any(windows, target_os = "linux"),
                any(feature = "session", feature = "windows-list")
            )
        )),
        expect(dead_code, reason = "only the watches call it")
    )]
    pub(crate) fn get_or_probe(&self, probes: &[Probe<'_>]) -> Result<&'static str, Unsupported> {
        let mut chosen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Chosen { result, keep: true }) = &*chosen {
            return result.clone();
        }
        let mut tried = Vec::new();
        let mut all_for_good = true;
        let working = probes.iter().find_map(|(name, probe)| {
            probe()
                .map_err(|failed| {
                    all_for_good &= matches!(failed, Failed::ForGood(_));
                    tried.push((*name, failed.why()));
                })
                .ok()
                .map(|()| *name)
        });
        let keep = working.is_some() && all_for_good;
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
#[non_exhaustive]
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
            ("a", &|| Err(Failed::Now("no a".to_string()))),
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
                Err(Failed::Now("not yet".to_string()))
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

    /// KDE lacks the wlroots protocol for as long as it runs, so its own backend is kept.
    #[test]
    fn a_fallback_is_kept_when_the_earlier_ones_can_never_work() {
        let choice = Choice::new();
        let runs = Cell::new(0);
        let wlr = || {
            runs.set(runs.get() + 1);
            Err(Failed::ForGood("no such protocol".to_string()))
        };
        let pick = || choice.get_or_probe(&[("wlr", &wlr), ("kde", &|| Ok(()))]);
        assert_eq!(pick(), Ok("kde"));
        assert_eq!(pick(), Ok("kde"));
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn a_choice_of_none_is_never_kept() {
        let choice = Choice::new();
        let never = || Err(Failed::ForGood("no such protocol".to_string()));
        assert!(choice.get_or_probe(&[("wlr", &never)]).is_err());
        assert_eq!(choice.get_or_probe(&[("wlr", &|| Ok(()))]), Ok("wlr"));
    }

    #[test]
    fn no_working_backend_names_each_one() {
        let choice = Choice::new();
        let got = choice.get_or_probe(&[
            ("a", &|| Err(Failed::Now("why a".to_string()))),
            ("b", &|| Err(Failed::Now("why b".to_string()))),
        ]);
        assert_eq!(
            got.unwrap_err().tried,
            [("a", "why a".to_string()), ("b", "why b".to_string())]
        );
    }
}
