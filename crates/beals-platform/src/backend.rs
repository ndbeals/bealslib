//! The backend chosen for each kind of query and watch: probed on first use, kept for the life of
//! the process (what a desktop supports doesn't change while it runs).

use std::sync::OnceLock;

use crate::Unsupported;

/// A backend's name and its probe: the backend, or why it can't run here.
pub(crate) type Probe<'a, B> = (&'static str, &'a dyn Fn() -> Result<B, String>);

/// One kind's choice: the first working backend, or why none worked.
pub(crate) struct Choice<B: Copy>(OnceLock<Result<B, Unsupported>>);

/// Each kind's choice, by the chosen backend's name.
pub(crate) static FOCUS: Choice<&'static str> = Choice::new();
pub(crate) static SESSION: Choice<&'static str> = Choice::new();
pub(crate) static WINDOWS: Choice<&'static str> = Choice::new();

impl<B: Copy> Choice<B> {
    pub(crate) const fn new() -> Self {
        Choice(OnceLock::new())
    }

    /// The first call runs `probes` in order and keeps the first `Ok`, or `Unsupported` naming
    /// each probe and why it failed; later calls return that without probing.
    #[cfg_attr(
        not(any(test, all(windows, any(feature = "session", feature = "windows-list")))),
        expect(dead_code, reason = "only the Windows watches call it")
    )]
    pub(crate) fn get_or_probe(&self, probes: &[Probe<'_, B>]) -> Result<B, Unsupported> {
        self.0
            .get_or_init(|| {
                let mut tried = Vec::new();
                for (name, probe) in probes {
                    match probe() {
                        Ok(b) => return Ok(b),
                        Err(why) => tried.push((*name, why)),
                    }
                }
                Err(Unsupported { tried })
            })
            .clone()
    }
}

/// The backend chosen for each kind, or why none was; `None` until that kind is first used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backends {
    pub focus: Option<Result<&'static str, Unsupported>>,
    pub session: Option<Result<&'static str, Unsupported>>,
    pub windows: Option<Result<&'static str, Unsupported>>,
}

/// The backend chosen for each kind so far, for logs.
pub fn backends() -> Backends {
    Backends {
        focus: FOCUS.0.get().cloned(),
        session: SESSION.0.get().cloned(),
        windows: WINDOWS.0.get().cloned(),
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
            Ok(7)
        };
        assert_eq!(choice.get_or_probe(&[("a", &probe)]), Ok(7));
        assert_eq!(choice.get_or_probe(&[("a", &probe)]), Ok(7));
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn the_choice_takes_the_first_working_backend() {
        let choice = Choice::new();
        let c_ran = Cell::new(false);
        let c = || {
            c_ran.set(true);
            Ok(3)
        };
        let got = choice.get_or_probe(&[
            ("a", &|| Err("no a".to_string())),
            ("b", &|| Ok(2)),
            ("c", &c),
        ]);
        assert_eq!(got, Ok(2));
        assert!(!c_ran.get());
    }

    #[test]
    fn no_working_backend_names_each_one() {
        let choice = Choice::<u8>::new();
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
