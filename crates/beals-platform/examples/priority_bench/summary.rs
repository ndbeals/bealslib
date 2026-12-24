//! Reads the files of a plan's runs and makes the tables.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use crate::probe::UNSEEN;
use crate::spec::Load;
use crate::stats::{Run, Sample, Verdict, compare, figures, run};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// A run's file.
#[derive(Default)]
struct Record {
    head: BTreeMap<String, String>,
    samples: BTreeMap<String, Vec<Sample>>,
    changes: Vec<(u64, i32)>,
}

impl Record {
    fn parse(text: &str) -> Result<Record> {
        let mut record = Record::default();
        let mut kind = None;
        for line in text.lines() {
            if let Some((key, value)) = line.split_once(": ") {
                record.head.insert(key.into(), value.into());
            } else if let Some(name) = line.strip_prefix("samples ") {
                kind = Some(name.to_owned());
                record.samples.insert(name.into(), vec![]);
            } else if line != "changes" {
                let numbers: Vec<&str> = line.split(' ').collect();
                match (&kind, &numbers[..]) {
                    (Some(kind), [t0, t1, t2]) => {
                        record
                            .samples
                            .get_mut(kind)
                            .expect("added above")
                            .push(Sample {
                                t0: t0.parse()?,
                                t1: t1.parse()?,
                                t2: t2.parse()?,
                            });
                    }
                    (None, [from, priority]) => {
                        record.changes.push((from.parse()?, priority.parse()?));
                    }
                    _ => return Err(format!("not a line of a run: {line}").into()),
                }
            }
        }
        Ok(record)
    }

    fn get(&self, key: &str) -> &str {
        self.head.get(key).map_or("", String::as_str)
    }

    /// The class and level it asked for, marked if elevated or if Windows gave another class.
    fn setting(&self) -> String {
        let mut name = format!("{} {}", self.get("class"), self.get("level"));
        if self.get("elevated") == "true" {
            name += " (elevated)";
        }
        if self.get("class_got") != self.get("class") {
            write!(name, " (got {})", self.get("class_got")).expect("a String");
        }
        name
    }
}

fn read(folders: &[&str]) -> Result<Vec<Record>> {
    let mut records = vec![];
    for folder in folders {
        for file in fs::read_dir(folder)? {
            let path = file?.path();
            // The others are `environment.txt` and `failures.txt`.
            if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().contains('_'))
            {
                let text = fs::read_to_string(&path)?;
                records.push(Record::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?);
            }
        }
    }
    Ok(records)
}

fn micros(nanos: Option<u64>) -> String {
    nanos.map_or("–".into(), |n| (n / 1000).to_string())
}

/// Load, kind and setting; a run with fewer waiters is a group of its own.
type Key = (usize, String, String);

fn groups(records: &[Record]) -> BTreeMap<Key, Vec<&[Sample]>> {
    let mut groups = BTreeMap::<Key, Vec<&[Sample]>>::new();
    for record in records {
        for (kind, samples) in &record.samples {
            let load = Load::ALL
                .iter()
                .position(|l| l.name() == record.get("load"));
            let kind = match record.get("what") {
                "event+message+timer" => kind.clone(),
                _ => format!("{kind} alone"),
            };
            groups
                .entry((load.unwrap_or(usize::MAX), kind, record.setting()))
                .or_default()
                .push(samples);
        }
    }
    groups
}

fn load_name(load: usize) -> &'static str {
    Load::ALL.get(load).map_or("?", |l| l.name())
}

pub fn markdown(folders: &[&str]) -> Result<String> {
    let records = read(folders)?;
    let mut out = String::new();
    let groups = groups(&records);
    if !groups.is_empty() {
        latency(&mut out, &groups)?;
        verdicts(&mut out, &groups)?;
    }
    if records.iter().any(|r| !r.changes.is_empty()) {
        traces(&mut out, &records)?;
    }
    context(&mut out, &records)?;
    Ok(out)
}

fn latency(out: &mut String, groups: &BTreeMap<Key, Vec<&[Sample]>>) -> Result<()> {
    writeln!(
        out,
        "## Lateness\n\nPercentiles and max in µs. The p99 range is that of the runs.\n\n\
         | load | kind | setting | runs | samples | p50 | p90 | p99 | p99 range | p99.9 | max | >0.5 ms | >1 ms | >2 ms | >5 ms | unsure >1 ms |\n\
         |---|---|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|"
    )?;
    for ((load, kind, setting), runs) in groups {
        let f = figures(&runs.concat());
        let mut p99s: Vec<u64> = runs
            .iter()
            .filter_map(|r| figures(r).percentiles[2])
            .collect();
        p99s.sort_unstable();
        let [p50, p90, p99, p999] = f.percentiles.map(micros);
        let [a, b, c, d] = f.over.map(|share| format!("{:.2}%", share * 100.0));
        writeln!(
            out,
            "| {} | {kind} | {setting} | {} | {} | {p50} | {p90} | {p99} | {}..{} | {p999} | {} | {a} | {b} | {c} | {d} | {:.2}% |",
            load_name(*load),
            runs.len(),
            f.count,
            micros(p99s.first().copied()),
            micros(p99s.last().copied()),
            f.max / 1000,
            f.unsure * 100.0,
        )?;
    }
    Ok(())
}

/// The pairs of settings the hypotheses compare.
const PAIRS: [(&str, &str); 6] = [
    ("high time-critical", "high pro-audio-critical"),
    ("high time-critical", "high pro-audio"),
    ("high time-critical", "high highest"),
    ("high time-critical", "normal time-critical"),
    ("high time-critical", "high pro-audio-then-tc"),
    ("high pro-audio-critical", "high pro-audio-then-tc"),
];

fn verdicts(out: &mut String, groups: &BTreeMap<Key, Vec<&[Sample]>>) -> Result<()> {
    writeln!(
        out,
        "\n## Comparisons\n\n| load | kind | first | second | verdict |\n|---|---|---|---|---|"
    )?;
    let runs = |key: &Key| -> Option<Vec<[Run; 2]>> {
        groups
            .get(key)?
            .iter()
            .map(|samples| run(samples))
            .collect()
    };
    for suffix in ["", " (elevated)"] {
        for (first, second) in PAIRS {
            for (load, kind, setting) in groups.keys() {
                if *setting != format!("{first}{suffix}") {
                    continue;
                }
                let second = (*load, kind.clone(), format!("{second}{suffix}"));
                let (Some(a), Some(b)) =
                    (runs(&(*load, kind.clone(), setting.clone())), runs(&second))
                else {
                    continue;
                };
                let verdict = match compare(&a, &b) {
                    Verdict::FirstBetter => "first is better",
                    Verdict::SecondBetter => "second is better",
                    Verdict::NoDifference => "no difference seen",
                    Verdict::Unclear => "unclear",
                };
                writeln!(
                    out,
                    "| {} | {kind} | {setting} | {} | {verdict} |",
                    load_name(*load),
                    second.2
                )?;
            }
        }
    }
    Ok(())
}

/// The priorities a thread had: their shares of the time, and the dips below its usual one.
struct Trace {
    shares: BTreeMap<i32, f64>,
    dips: usize,
    /// The middle length of a dip and time from one to the next, in ns.
    dip: Option<u64>,
    every: Option<u64>,
}

fn trace(changes: &[(u64, i32)], end: u64) -> Trace {
    let ends = changes.iter().skip(1).map(|c| c.0).chain([end]);
    let spans: Vec<(u64, u64, i32)> = changes
        .iter()
        .zip(ends)
        .map(|(&(from, priority), to)| (from, to.saturating_sub(from), priority))
        .collect();
    let mut shares = BTreeMap::new();
    for &(_, time, priority) in &spans {
        *shares.entry(priority).or_insert(0.0) += time as f64 / end.max(1) as f64;
    }
    let usual = shares
        .iter()
        .filter(|&(&p, _)| p != UNSEEN)
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(&p, _)| p);
    let dips: Vec<_> = spans
        .iter()
        .filter(|s| s.2 < usual && s.2 != UNSEEN)
        .collect();
    let middle = |mut all: Vec<u64>| {
        all.sort_unstable();
        all.get(all.len() / 2).copied()
    };
    Trace {
        dips: dips.len(),
        dip: middle(dips.iter().map(|d| d.1).collect()),
        every: middle(dips.windows(2).map(|w| w[1].0 - w[0].0).collect()),
        shares,
    }
}

fn traces(out: &mut String, records: &[Record]) -> Result<()> {
    writeln!(
        out,
        "\n## Current priority over time\n\nEach row is a run. Share of the time at each priority (-1: not seen).\n\n\
         | load | setting | thread | shares | dips | dip, µs | every, µs | CPU used |\n|---|---|---|---|--:|--:|--:|--:|"
    )?;
    let mut rows = vec![];
    for r in records.iter().filter(|r| !r.changes.is_empty()) {
        let end: u64 = r.get("trace_ns").parse()?;
        let cpu: f64 = r.get("trace_cpu_share").parse()?;
        let t = trace(&r.changes, end);
        let shares: Vec<_> = t
            .shares
            .iter()
            .map(|(p, share)| format!("{p}: {:.1}%", share * 100.0))
            .collect();
        rows.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} | {:.0}% |",
            r.get("load"),
            r.setting(),
            r.get("what").trim_start_matches("trace-"),
            shares.join(", "),
            t.dips,
            micros(t.dip),
            micros(t.every),
            cpu * 100.0,
        ));
    }
    rows.sort();
    writeln!(out, "{}", rows.join("\n"))?;
    Ok(())
}

/// What Windows reported for each setting and load, to check that they took effect.
fn context(out: &mut String, records: &[Record]) -> Result<()> {
    let mut settings = BTreeMap::<_, BTreeMap<_, usize>>::new();
    let mut loads = BTreeMap::<_, Vec<_>>::new();
    for r in records {
        for (key, value) in &r.head {
            if key.starts_with("priorities_") {
                *settings
                    .entry(r.setting())
                    .or_default()
                    .entry(value)
                    .or_default() += 1;
            }
        }
        loads.entry(r.get("load")).or_default().push(r);
    }
    writeln!(
        out,
        "\n## Read back\n\n`[(GetThreadPriority, current priority) after setting it, the same at the end]`: runs\n"
    )?;
    for (setting, seen) in settings {
        writeln!(out, "- {setting}: {seen:?}")?;
    }
    writeln!(
        out,
        "\n| load | runs | CPU busy | timer, 100 ns | an example of what the load saw |\n|---|--:|---|---|---|"
    )?;
    for (load, runs) in loads {
        let range = |key: &str| {
            let mut all: Vec<&str> = runs.iter().map(|r| r.get(key)).collect();
            all.sort_unstable();
            format!("{}..{}", all[0], all[all.len() - 1])
        };
        writeln!(
            out,
            "| {load} | {} | {} | {} | {} |",
            runs.len(),
            range("cpu_busy"),
            range("timer_resolution_100ns"),
            runs[0].get("load_said")
        )?;
    }
    Ok(())
}

/// Fails if a control shows that the runs so far prove nothing: a normal thread must be late when every
/// CPU is busy, and not when the PC is idle.
pub fn check_controls(folder: &Path) -> Result<()> {
    let records = read(&[&folder.to_string_lossy()])?;
    let control = |load: &str| {
        let samples: Vec<Sample> = records
            .iter()
            .filter(|r| r.get("level") == "normal-no-boost" && r.get("load") == load)
            .filter_map(|r| r.samples.get("event"))
            .flatten()
            .copied()
            .collect();
        (!samples.is_empty()).then(|| figures(&samples))
    };
    if let Some(full) = control("full")
        && full.over[1] < 0.05
    {
        return Err(format!(
            "control: only {:.1}% late under full load",
            full.over[1] * 100.0
        )
        .into());
    }
    if let Some(idle) = control("idle")
        && idle.over[1] + idle.unsure > 0.01
    {
        return Err(format!(
            "control: {:.1}% late when idle",
            (idle.over[1] + idle.unsure) * 100.0
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_read_back() {
        let r = Record::parse("class: high\npriorities_event: [(15, 15), (15, 15)]\nsamples event\n1 2 3\nsamples timer\n").unwrap();
        assert_eq!(r.get("class"), "high");
        assert_eq!(
            r.samples["event"],
            [Sample {
                t0: 1,
                t1: 2,
                t2: 3
            }]
        );
        assert!(r.samples["timer"].is_empty());
        let r = Record::parse("class: high\nchanges\n0 26\n8 4\n").unwrap();
        assert_eq!(r.changes, [(0, 26), (8, 4)]);
        assert!(Record::parse("1 2 3").is_err());
    }

    #[test]
    fn dips_are_found_in_a_trace() {
        let t = trace(
            &[(0, 26), (8, 4), (10, 26), (18, 4), (20, 26), (28, UNSEEN)],
            40,
        );
        assert_eq!((t.dips, t.dip, t.every), (2, Some(2), Some(10)));
        assert!((t.shares[&26] - 0.6).abs() < 1e-9);
        assert!((t.shares[&UNSEEN] - 0.3).abs() < 1e-9);
    }
}
