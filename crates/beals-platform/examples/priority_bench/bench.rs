//! The commands: a plan runs each of its jobs in a new process, which starts its load in another.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::w;

use crate::probe::Target;
use crate::spec::{Class, Job, Kind, Level, Load, What, plan};
use crate::stats::Rng;
use crate::{load, os, probe, summary};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "\
priority_bench plan <pilot|main|trace|baseline|input|elevated> [rounds] [seconds]
    Runs a plan, 5 rounds of 12 s each unless told otherwise, into a new folder under
    target/priority-bench. 'input' needs BEALS_LIVE_INPUT=1, 'elevated' an
    administrator's terminal; 'baseline' is the latter's match without one.
priority_bench summarize <folder>...
    Prints the results as Markdown tables.
priority_bench realtime
    Asks for the REALTIME class, prints what Windows gave, and ends.";

/// Opts in to `SendInput` and the keyboard hook. Agents never set it.
const LIVE_INPUT: &str = "BEALS_LIVE_INPUT";

/// From the start of the load to the first sample.
const SETTLE: Duration = Duration::from_millis(300);
/// How much longer than planned the last samples may take before the load ends by itself.
const MARGIN: Duration = Duration::from_secs(25);

pub fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["plan", name] => run_plan(name, 5, 12),
        ["plan", name, rounds] => run_plan(name, rounds.parse()?, 12),
        ["plan", name, rounds, secs] => run_plan(name, rounds.parse()?, secs.parse()?),
        ["summarize", ref folders @ ..] if !folders.is_empty() => {
            print!("{}", summary::markdown(folders)?);
            Ok(())
        }
        ["realtime"] => {
            println!("elevated: {}", beals_platform::is_elevated()?);
            println!("asked for realtime, got {}", os::set_class(Class::Realtime));
            Ok(())
        }
        // The two below are started by `plan`.
        ["run", class, level, load, what, secs, out] => run(
            &Job {
                class: Class::parse(class)?,
                level: Level::parse(level)?,
                load: Load::parse(load)?,
                what: parse_what(what)?,
            },
            Duration::from_secs(secs.parse()?),
            Path::new(out),
        ),
        ["load", load, millis, parent] => Ok(load::main(
            Load::parse(load)?,
            Duration::from_millis(millis.parse()?),
            parent.parse()?,
        )?),
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}

fn what_name(what: &What) -> String {
    match what {
        What::Trace { spin: true } => "trace-spin".into(),
        What::Trace { spin: false } => "trace-wait".into(),
        What::Latency(kinds) => kinds.iter().map(|k| k.name()).collect::<Vec<_>>().join("+"),
    }
}

fn parse_what(name: &str) -> Result<What> {
    Ok(match name {
        "trace-spin" => What::Trace { spin: true },
        "trace-wait" => What::Trace { spin: false },
        kinds => What::Latency(
            kinds
                .split('+')
                .map(Kind::parse)
                .collect::<std::result::Result<_, _>>()?,
        ),
    })
}

fn sends_input(job: &Job) -> bool {
    matches!(&job.what, What::Latency(kinds) if kinds.iter().any(|k| k.is_input()))
}

fn check_opt_in(job: &Job) -> Result<()> {
    if sends_input(job) && std::env::var(LIVE_INPUT).as_deref() != Ok("1") {
        return Err(format!("this sends input: set {LIVE_INPUT}=1 to allow it").into());
    }
    Ok(())
}

fn run_plan(name: &str, rounds: u32, secs: u32) -> Result<()> {
    let jobs = plan(name).ok_or_else(|| format!("no plan {name}\n{HELP}"))?;
    if secs == 0 || secs > 60 {
        return Err("a run takes 1 to 60 s".into());
    }
    jobs.iter().try_for_each(check_opt_in)?;
    if name == "elevated" && !beals_platform::is_elevated()? {
        return Err("run this one in an administrator's terminal".into());
    }
    let since = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let id = format!("{}-{}-{name}", since.as_secs(), std::process::id());
    let folder = PathBuf::from("target/priority-bench").join(id);
    fs::create_dir_all(folder.parent().expect("it has one"))?;
    // Fails if it is there: no run writes over another.
    fs::create_dir(&folder)?;
    let seed = u64::try_from(since.as_nanos() % u128::from(u64::MAX))? | 1;
    fs::write(folder.join("environment.txt"), environment(seed)?)?;
    let total = jobs.len() * rounds as usize;
    println!("{total} runs of {secs} s into {}", folder.display());
    let mut rng = Rng(seed);
    let began = Instant::now();
    let mut failed = 0;
    for round in 0..rounds {
        let mut order: Vec<usize> = (0..jobs.len()).collect();
        rng.shuffle(&mut order);
        for (i, &job) in order.iter().enumerate() {
            let job = &jobs[job];
            let file = folder.join(format!(
                "{round}-{i:03}_{}_{}_{}_{}.txt",
                job.class.name(),
                job.level.name(),
                job.load.name(),
                what_name(&job.what)
            ));
            if let Err(e) = run_apart(job, secs, &file) {
                failed += 1;
                let line = format!("FAILED {}: {e}", file.display());
                println!("{line}");
                let mut log = fs::File::options()
                    .create(true)
                    .append(true)
                    .open(folder.join("failures.txt"))?;
                io::Write::write_all(&mut log, (line + "\n").as_bytes())?;
            }
        }
        println!(
            "round {} of {rounds} done after {} min, {failed} failed",
            round + 1,
            began.elapsed().as_secs() / 60
        );
        summary::check_controls(&folder)?;
    }
    if failed > 0 {
        return Err(format!("{failed} of {total} runs failed").into());
    }
    Ok(())
}

/// Runs `job` in a new process, for a limited time.
fn run_apart(job: &Job, secs: u32, file: &Path) -> Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .args(["run", job.class.name(), job.level.name(), job.load.name()])
        .args([&what_name(&job.what), &secs.to_string()])
        .arg(file)
        .stderr(Stdio::piped())
        .spawn()?;
    let limit = Instant::now() + Duration::from_secs(u64::from(secs) + 40);
    loop {
        if let Some(status) = child.try_wait()? {
            let mut said = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                io::Read::read_to_string(&mut stderr, &mut said)?;
            }
            return if status.success() {
                Ok(())
            } else {
                Err(format!("{status}: {}", said.trim()).into())
            };
        }
        if Instant::now() > limit {
            // Its load sees that it is gone and ends too.
            child.kill()?;
            child.wait()?;
            return Err("took too long".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn environment(seed: u64) -> Result<String> {
    let version = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let profile = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile");
    let number = |key, value| {
        os::registry_number(key, value).map_or("not set".to_owned(), |n| n.to_string())
    };
    let first_line = |program: &str, args: &[&str]| -> Result<String> {
        let out = Command::new(program).args(args).output()?.stdout;
        Ok(String::from_utf8_lossy(&out).trim().to_owned())
    };
    Ok(format!(
        "windows: {} (update {})\ncpu: {}\nlogical_cpus: {}\nkinds_of_cores: {}\npower_plan: {}\n\
         system_responsiveness: {}\nseed: {seed}\n",
        first_line("cmd", &["/c", "ver"])?,
        number(version, w!("UBR")),
        std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default(),
        std::thread::available_parallelism()?,
        os::core_kinds(),
        first_line("powercfg", &["/getactivescheme"])?,
        number(profile, w!("SystemResponsiveness")),
    ))
}

/// The load of a run. Its process is stopped if the run fails.
struct Running {
    child: Child,
    output: BufReader<std::process::ChildStdout>,
}

impl Running {
    fn start(load: Load, time: Duration) -> Result<Running> {
        let mut child = Command::new(std::env::current_exe()?)
            .args(["load", load.name(), &time.as_millis().to_string()])
            .arg(std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = BufReader::new(child.stdout.take().expect("piped"));
        let mut running = Running { child, output };
        let line = running.line()?;
        if line != "ready" {
            return Err(format!("the load said {line:?}").into());
        }
        Ok(running)
    }

    fn line(&mut self) -> io::Result<String> {
        let mut line = String::new();
        self.output.read_line(&mut line)?;
        Ok(line.trim().to_owned())
    }

    fn finish(mut self) -> Result<String> {
        if self.child.try_wait()?.is_some() {
            return Err("the load ended before the samples did".into());
        }
        // Tells it to end.
        drop(self.child.stdin.take());
        let said = self.line()?;
        if !self.child.wait()?.success() {
            return Err("the load failed".into());
        }
        Ok(said)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// For a thread that only waits for a measured one: at a normal priority it could starve afterwards.
fn collector() {
    os::pin(os::last_cpu());
    os::apply(Level::TimeCritical).expect("our own thread");
}

/// Starts `load`, lets it settle, opens `start` and gives what `finish` waits for. The load runs until
/// then, however late a starved thread is: ending it first would hide the worst samples.
fn under_load<T>(
    load: Load,
    time: Duration,
    start: &Barrier,
    text: &mut String,
    finish: impl FnOnce() -> T,
) -> Result<T> {
    let busy = matches!(load, Load::OwnBusy | Load::OwnBusyFull);
    let other = !matches!(load, Load::Idle | Load::OwnBusy);
    let running = other
        .then(|| Running::start(load, SETTLE + time + MARGIN))
        .transpose()?;
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        if busy {
            let limit = Instant::now() + SETTLE + time + MARGIN;
            let stop = &stop;
            s.spawn(move || {
                os::apply(Level::Highest).expect("our own thread");
                while !stop.load(Ordering::Relaxed) && Instant::now() < limit {
                    load::spin_for(Duration::from_micros(200));
                }
            });
        }
        std::thread::sleep(SETTLE);
        let (idle, all) = os::system_times();
        start.wait();
        let result = finish();
        let (idle_after, all_after) = os::system_times();
        stop.store(true, Ordering::Relaxed);
        let share = (idle_after - idle).as_secs_f64() / (all_after - all).as_secs_f64();
        writeln!(text, "cpu_busy: {:.3}", 1.0 - share)?;
        writeln!(text, "timer_resolution_100ns: {}", os::timer_resolution())?;
        if let Some(running) = running {
            writeln!(text, "load_said: {}", running.finish()?)?;
        }
        Ok(result)
    })
}

fn run(job: &Job, time: Duration, out: &Path) -> Result<()> {
    check_opt_in(job)?;
    let class = os::set_class(job.class);
    // This thread sleeps nearly all the time. At a lower level the load would hold it up.
    os::apply(Level::TimeCritical)?;
    let elevated = beals_platform::is_elevated()?;
    let mut text = String::new();
    writeln!(text, "class: {}", job.class.name())?;
    writeln!(text, "class_got: {class}")?;
    writeln!(text, "level: {}", job.level.name())?;
    writeln!(text, "load: {}", job.load.name())?;
    writeln!(text, "what: {}", what_name(&job.what))?;
    writeln!(text, "elevated: {elevated}")?;

    // A thread that fails must not leave the others waiting for it.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        std::process::exit(1);
    }));
    let seed = u64::from(std::process::id()) << 20 | 1;
    let level = job.level;
    let mut results = String::new();
    // `start` opens once every measuring thread is set up and the load has settled.
    match &job.what {
        What::Latency(kinds) => {
            let start = Barrier::new(kinds.len() + 1);
            let target = Target {
                level,
                avoid_last_cpu: job.load.is_burst(),
            };
            let measured = std::thread::scope(|s| {
                let threads: Vec<_> = (0..)
                    .zip(kinds)
                    .map(|(i, &kind)| {
                        let start = &start;
                        s.spawn(move || {
                            collector();
                            probe::measure(kind, target, time, start, seed + 2 * i)
                        })
                    })
                    .collect();
                under_load(job.load, time, &start, &mut text, || {
                    threads
                        .into_iter()
                        .map(|t| t.join().expect("it exits on a panic"))
                        .collect::<Vec<_>>()
                })
            })?;
            for (kind, measured) in kinds.iter().zip(measured) {
                let name = kind.name();
                writeln!(text, "priorities_{name}: {:?}", measured.priorities)?;
                let sets = match kind {
                    Kind::Send => vec![(name, measured.calls), ("wake-send", measured.samples)],
                    _ => vec![(name, measured.samples)],
                };
                for (name, samples) in sets {
                    writeln!(results, "samples {name}")?;
                    for s in samples {
                        writeln!(results, "{} {} {}", s.t0, s.t1, s.t2)?;
                    }
                }
            }
        }
        &What::Trace { spin } => {
            let start = Arc::new(Barrier::new(3));
            let thread = {
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    collector();
                    probe::trace(level, spin, time, &start, seed)
                })
            };
            let trace = under_load(job.load, time, &start, &mut text, || {
                thread.join().expect("it exits on a panic")
            })?;
            writeln!(text, "priorities_trace: {:?}", trace.priorities)?;
            writeln!(text, "trace_ns: {}", trace.time)?;
            let share = trace.cpu.as_secs_f64() / trace.cpu_over.as_secs_f64();
            writeln!(text, "trace_cpu_share: {share:.3}")?;
            writeln!(results, "changes")?;
            for (from, priority) in trace.changes {
                writeln!(results, "{from} {priority}")?;
            }
        }
    }
    let mut file = fs::File::create_new(out)?;
    io::Write::write_all(&mut file, (text + &results).as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_read_back() {
        for name in ["pilot", "main", "trace", "baseline", "input", "elevated"] {
            for job in plan(name).unwrap() {
                assert_eq!(parse_what(&what_name(&job.what)).unwrap(), job.what);
            }
        }
    }

    #[test]
    fn input_needs_the_opt_in() {
        // Agents and CI never set it.
        if std::env::var_os(LIVE_INPUT).is_none() {
            // What `run_plan` asks: its controls send nothing, but the plan as a whole is refused.
            assert!(
                plan("input")
                    .unwrap()
                    .iter()
                    .try_for_each(check_opt_in)
                    .is_err()
            );
            assert!(
                plan("main")
                    .unwrap()
                    .iter()
                    .all(|j| check_opt_in(j).is_ok())
            );
        }
    }
}
