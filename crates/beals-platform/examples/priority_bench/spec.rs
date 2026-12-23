//! What is measured: the thread settings, the loads and the plans made of them.

/// A thread's setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Normal,
    /// NORMAL without the boost Windows gives a thread that wakes: the control that must be late.
    NormalNoBoost,
    Highest,
    TimeCritical,
    ProAudio,
    ProAudioCritical,
    Games,
    /// MMCSS "Pro Audio", then `SetThreadPriority(TIME_CRITICAL)`.
    ProAudioThenTimeCritical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Normal,
    High,
    Realtime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    Idle,
    /// Normal-priority spinners on half the logical CPUs, one on each, and two on each.
    Half,
    Full,
    Double,
    /// A thread on each logical CPU that streams through more memory than the caches hold.
    Memory,
    /// One spinner on each logical CPU, and a thread that writes to the disk.
    Disk,
    /// Load at 15 or above on all but two logical CPUs, which get normal spinners.
    P15,
    Games,
    ProAudio,
    /// The same on all but the last logical CPU at once, 5 ms on and 15 ms off. The measured thread may
    /// not use that CPU either, so every one it may use is busy.
    P15Burst,
    GamesBurst,
    ProAudioBurst,
    /// One busy HIGHEST thread in the measured process, alone and with `Full`.
    OwnBusy,
    OwnBusyFull,
}

macro_rules! names {
    ($type:ty { $($name:literal = $value:path),+ $(,)? }) => {
        impl $type {
            pub const ALL: &[Self] = &[$($value),+];

            pub fn name(self) -> &'static str {
                match self { $($value => $name),+ }
            }

            pub fn parse(name: &str) -> Result<Self, String> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|v| v.name() == name)
                    .ok_or_else(|| format!("unknown name: {name}"))
            }
        }
    };
}

names!(Level {
    "normal" = Level::Normal,
    "normal-no-boost" = Level::NormalNoBoost,
    "highest" = Level::Highest,
    "time-critical" = Level::TimeCritical,
    "pro-audio" = Level::ProAudio,
    "pro-audio-critical" = Level::ProAudioCritical,
    "games" = Level::Games,
    "pro-audio-then-tc" = Level::ProAudioThenTimeCritical,
});

names!(Class {
    "normal" = Class::Normal,
    "high" = Class::High,
    "realtime" = Class::Realtime,
});

names!(Load {
    "idle" = Load::Idle,
    "half" = Load::Half,
    "full" = Load::Full,
    "double" = Load::Double,
    "memory" = Load::Memory,
    "disk" = Load::Disk,
    "p15" = Load::P15,
    "games" = Load::Games,
    "pro-audio" = Load::ProAudio,
    "p15-burst" = Load::P15Burst,
    "games-burst" = Load::GamesBurst,
    "pro-audio-burst" = Load::ProAudioBurst,
    "own-busy" = Load::OwnBusy,
    "own-busy-full" = Load::OwnBusyFull,
});

/// What a run measures: how late a thread wakes, or its input calls (opt-in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Event,
    Message,
    Timer,
    /// How long `SendInput` takes, and (as `wake-send`) the time from the signal until it returns.
    Send,
    /// From just before `SendInput` to our own low-level hook's callback.
    Hook,
}

names!(Kind {
    "event" = Kind::Event,
    "message" = Kind::Message,
    "timer" = Kind::Timer,
    "send" = Kind::Send,
    "hook" = Kind::Hook,
});

impl Load {
    pub fn is_burst(self) -> bool {
        matches!(
            self,
            Load::P15Burst | Load::GamesBurst | Load::ProAudioBurst
        )
    }
}

impl Kind {
    /// Sends input, so it needs the opt-in variable.
    pub fn is_input(self) -> bool {
        matches!(self, Kind::Send | Kind::Hook)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Lateness, with one waiter for each kind.
    Latency(Vec<Kind>),
    /// The thread's current priority over time, while it mostly waits or spins.
    Trace { spin: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub class: Class,
    pub level: Level,
    pub load: Load,
    pub what: What,
}

const WAKES: [Kind; 3] = [Kind::Event, Kind::Message, Kind::Timer];

const LEVELS: [Level; 6] = [
    Level::Normal,
    Level::Highest,
    Level::TimeCritical,
    Level::ProAudio,
    Level::ProAudioCritical,
    Level::Games,
];

fn latency(class: Class, level: Level, load: Load, kinds: &[Kind]) -> Job {
    Job {
        class,
        level,
        load,
        what: What::Latency(kinds.to_vec()),
    }
}

fn controls(kinds: &[Kind]) -> [Job; 2] {
    [Load::Idle, Load::Full].map(|load| latency(Class::Normal, Level::NormalNoBoost, load, kinds))
}

/// The jobs of one round of the plan `name`.
pub fn plan(name: &str) -> Option<Vec<Job>> {
    let mut jobs = Vec::new();
    match name {
        "pilot" => {
            jobs.extend(controls(&WAKES));
            for level in [Level::TimeCritical, Level::ProAudioCritical] {
                jobs.push(latency(Class::High, level, Load::Full, &WAKES));
                // One waiter at a time: do three disturb each other?
                for kind in WAKES {
                    jobs.push(latency(Class::High, level, Load::Full, &[kind]));
                }
            }
        }
        "main" => {
            let high = LEVELS.map(|l| (Class::High, l));
            let settings: Vec<_> = LEVELS
                .map(|l| (Class::Normal, l))
                .into_iter()
                .chain(high)
                .chain([(Class::High, Level::ProAudioThenTimeCritical)])
                .collect();
            for &(class, level) in &settings {
                for load in [
                    Load::Idle,
                    Load::Half,
                    Load::Full,
                    Load::Double,
                    Load::Memory,
                    Load::Disk,
                    Load::P15,
                    Load::Games,
                    Load::ProAudio,
                ] {
                    jobs.push(latency(class, level, load, &WAKES));
                }
                if class == Class::High {
                    for load in [Load::P15Burst, Load::GamesBurst, Load::ProAudioBurst] {
                        jobs.push(latency(class, level, load, &WAKES));
                    }
                }
            }
            for level in [Level::Highest, Level::TimeCritical, Level::ProAudioCritical] {
                for load in [Load::OwnBusy, Load::OwnBusyFull] {
                    jobs.push(latency(Class::High, level, load, &WAKES));
                }
            }
            jobs.extend(controls(&WAKES));
        }
        "trace" => {
            for level in [
                Level::Highest,
                Level::TimeCritical,
                Level::ProAudio,
                Level::ProAudioCritical,
                Level::Games,
                Level::ProAudioThenTimeCritical,
            ] {
                for load in [Load::Idle, Load::Full, Load::Double] {
                    for spin in [false, true] {
                        jobs.push(Job {
                            class: Class::High,
                            level,
                            load,
                            what: What::Trace { spin },
                        });
                    }
                }
            }
        }
        "input" => {
            for level in [
                Level::Highest,
                Level::TimeCritical,
                Level::ProAudioCritical,
                Level::ProAudioThenTimeCritical,
            ] {
                for load in [Load::Idle, Load::Full, Load::Games, Load::P15] {
                    for kind in [Kind::Send, Kind::Hook] {
                        jobs.push(latency(Class::High, level, load, &[kind]));
                    }
                }
            }
            jobs.extend(controls(&[Kind::Event]));
            // No hook at this level: a late one would hold up the user's typing.
            jobs.push(latency(
                Class::Normal,
                Level::NormalNoBoost,
                Load::Full,
                &[Kind::Send],
            ));
        }
        // The same without elevation, to compare with.
        "baseline" | "elevated" => {
            jobs.extend(controls(&WAKES));
            let mut settings = vec![
                (Class::High, Level::Highest),
                (Class::High, Level::TimeCritical),
                (Class::High, Level::ProAudioCritical),
            ];
            if name == "elevated" {
                settings.push((Class::Realtime, Level::TimeCritical));
            }
            for (class, level) in settings {
                for load in [Load::Idle, Load::Full, Load::Games] {
                    jobs.push(latency(class, level, load, &WAKES));
                }
            }
        }
        _ => return None,
    }
    Some(jobs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_read_back() {
        for &v in Level::ALL {
            assert_eq!(Level::parse(v.name()), Ok(v));
        }
        for &v in Load::ALL {
            assert_eq!(Load::parse(v.name()), Ok(v));
        }
        assert!(Class::parse("HIGH").is_err());
    }

    #[test]
    fn the_main_plan_has_each_combination_once() {
        let jobs = plan("main").unwrap();
        assert_eq!(jobs.len(), 146);
        for (i, job) in jobs.iter().enumerate() {
            assert!(!jobs[..i].contains(job), "{job:?}");
        }
    }

    /// Agents run these: no input, and no REALTIME.
    #[test]
    fn only_the_users_plans_send_input_or_ask_for_realtime() {
        for name in ["pilot", "main", "trace", "baseline"] {
            for job in plan(name).unwrap() {
                assert_ne!(job.class, Class::Realtime);
                if let What::Latency(kinds) = job.what {
                    assert!(!kinds.iter().any(|k| k.is_input()));
                }
            }
        }
    }
}
