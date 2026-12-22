//! `beals`: apply project templates and keep them up to date, and version and tag releases.

use std::io::{ErrorKind, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use anyhow::{Context, Result, ensure};
use beals::dry_run::DryRun;
use beals::engine::{AllDecisions, DISK, Engine, NeedsVars, Plan, execute};
use beals::git;
use beals::list::table;
use beals::lock::LOCK_PATH;
use beals::merge::{Note, NoteKind};
use beals::semver::{self, Part};
use beals::template::{Template, builtin};
use beals::tui::{self, terminal::is_interactive};
use ratatui::crossterm::queue;
use ratatui::crossterm::style::{Color, Print, ResetColor, SetForegroundColor};
use usage_rs::{Args, Cli, Subcommands};

/// Apply project templates and keep them up to date, and version and tag releases.
#[derive(Cli)]
#[usage(bin = "beals", version)]
struct Cli {
    /// Check and say what would change, but change nothing
    #[usage(short = 'n', long, global)]
    dry_run: bool,
    #[usage(subcommand)]
    command: Commands,
}

#[derive(Subcommands)]
enum Commands {
    /// Add a template to a project, never changing what is already there
    Apply(ApplyArgs),
    /// Show what `update` would change, or your own changes with `--mine` (through `delta`, if it is
    /// installed)
    Diff(DiffArgs),
    /// Merge template changes into the project
    Update(UpdateArgs),
    /// Version math and releases
    Semver(SemverArgs),
}

#[derive(Args)]
struct SemverArgs {
    #[usage(subcommand)]
    command: SemverCommands,
}

#[derive(Subcommands)]
enum SemverCommands {
    /// Print the next version
    Bump(BumpArgs),
    /// Print whether the first version is less, equal or greater
    Compare(CompareArgs),
    /// Exit 0 for a valid version, 1 otherwise
    Check(CheckArgs),
    /// Print the workspace version
    Get(GetArgs),
    /// Fail unless the newest vX.Y.Z tag reachable from HEAD is the workspace version
    CheckTag(GetArgs),
    /// Write the workspace version
    Set(SetArgs),
    /// Bump the workspace version, commit and tag it locally (push only with --push)
    Release(ReleaseArgs),
}

#[derive(Args)]
struct BumpArgs {
    /// Which part to increase: major, minor or patch
    #[usage(value_enum)]
    part: Part,
    /// The version to bump
    version: String,
}

#[derive(Args)]
struct CompareArgs {
    a: String,
    b: String,
}

#[derive(Args)]
struct CheckArgs {
    version: String,
}

#[derive(Args)]
struct GetArgs {
    /// Project directory (default: `.`)
    dir: Option<PathBuf>,
}

#[derive(Args)]
struct ReleaseArgs {
    /// Which part to increase: major, minor or patch
    #[usage(value_enum)]
    part: Part,
    /// Project directory (default: `.`)
    dir: Option<PathBuf>,
    /// Then push main and the new tag to origin
    #[usage(long)]
    push: bool,
}

#[derive(Args)]
struct SetArgs {
    version: String,
    /// Project directory (default: `.`)
    dir: Option<PathBuf>,
}

#[derive(Args)]
#[usage(after_help = include_str!(concat!(env!("OUT_DIR"), "/apply-help.txt")))]
struct ApplyArgs {
    /// Template to apply; without one (or as `list`) print the templates
    template: Option<String>,
    /// Project directory, created if needed (default: `.`)
    dir: Option<PathBuf>,
    /// Set a template variable, as name=value; repeatable
    #[usage(long)]
    set: Vec<String>,
    /// Never ask questions on a terminal; use the defaults and `--set`
    #[usage(long)]
    no_tui: bool,
}

#[derive(Args)]
struct UpdateArgs {
    /// Project directory (default: `.`)
    dir: Option<PathBuf>,
    /// Only this applied template
    #[usage(long)]
    template: Option<String>,
    /// Set a template variable the update needs, as name=value; repeatable. It overrides a stored
    /// value in every selected template that declares the name
    #[usage(long)]
    set: Vec<String>,
    /// Never ask questions on a terminal; list conflicts as markers and notes
    #[usage(long)]
    no_tui: bool,
}

#[derive(Args)]
struct DiffArgs {
    /// Project directory (default: `.`)
    dir: Option<PathBuf>,
    /// Only this applied template
    #[usage(long)]
    template: Option<String>,
    /// Show how the project differs from its templates instead
    #[usage(long)]
    mine: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(cli.command, cli.dry_run).unwrap_or_else(|e| {
        eprintln!("error: {e:#}");
        ExitCode::from(2)
    })
}

fn run(command: Commands, dry_run: bool) -> Result<ExitCode> {
    match command {
        Commands::Apply(a) => apply(a, dry_run).map(|()| ExitCode::SUCCESS),
        Commands::Diff(a) => diff(a).map(|()| ExitCode::SUCCESS),
        Commands::Update(a) => update(a, dry_run),
        Commands::Semver(a) => run_semver(a.command, dry_run),
    }
}

fn here() -> PathBuf {
    PathBuf::from(".")
}

fn engine(templates: &[Template]) -> Engine<'_> {
    Engine {
        templates,
        version: env!("CARGO_PKG_VERSION"),
    }
}

fn apply(a: ApplyArgs, dry_run: bool) -> Result<()> {
    let templates = builtin()?;
    let engine = engine(&templates);
    match a.template.as_deref() {
        None | Some("list") => print!("{}", table(&templates)),
        Some(template) => {
            let dir = a.dir.unwrap_or_else(here);
            let plan = if is_interactive() && !a.no_tui {
                let values = engine.proposed_vars(&dir, template, &a.set)?;
                let t = find(&templates, template)?;
                engine.plan_apply_vars(&dir, template, tui::fill(t, values, &dir)?)?
            } else {
                engine.plan_apply(&dir, template, &a.set)?
            };
            carry_out(&dir, &plan, dry_run)?;
        }
    }
    Ok(())
}

fn diff(a: DiffArgs) -> Result<()> {
    let templates = builtin()?;
    let engine = engine(&templates);
    let dir = a.dir.unwrap_or_else(here);
    let only = a.template.as_deref();
    if a.mine {
        return print_diff(&engine.diff(&dir, only)?);
    }
    let (diff, notes) = engine.diff_update(&dir, only)?;
    print_diff(&diff)?;
    // A skipped file is reported on every update, also when there is nothing to do.
    for note in notes.iter().filter(|n| n.kind != NoteKind::Skipped) {
        // Not on stdout, so a piped diff stays a plain patch.
        eprintln!("{}", describe(note));
    }
    Ok(())
}

fn describe(note: &Note) -> String {
    let kind = format!("{:?}", note.kind).to_lowercase();
    format!("{kind} {}: {}", note.path, note.detail)
}

/// Prints a patch: on a terminal through `delta` or else coloured, piped as it is.
fn print_diff(diff: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    if diff.is_empty() || !out.is_terminal() {
        out.write_all(diff.as_bytes())?;
        return Ok(());
    }
    // `delta` colours even with NO_COLOR set.
    if std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && delta(diff)? {
        return Ok(());
    }
    for line in diff.lines() {
        // The `---` and `+++` file names get their side's colour too, as a legend.
        let colour = match line.as_bytes().first() {
            Some(b'-') => Color::DarkRed,
            Some(b'+') => Color::DarkGreen,
            Some(b'@') => Color::DarkCyan,
            Some(b'd') => Color::DarkYellow,
            _ => Color::Reset,
        };
        queue!(
            out,
            SetForegroundColor(colour),
            Print(line),
            ResetColor,
            Print("\n")
        )?;
    }
    out.flush()?;
    Ok(())
}

/// Shows `diff` through `delta`; false if it is not installed.
fn delta(diff: &str) -> Result<bool> {
    let child = Command::new("delta")
        .args(["--minus-style", "syntax auto"])
        .args(["--minus-emph-style", "syntax auto"])
        .arg("--keep-plus-minus-markers")
        .stdin(Stdio::piped())
        .spawn();
    let mut child = match child {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        child => child.context("starting delta")?,
    };
    let sent = child
        .stdin
        .take()
        .map_or(Ok(()), |mut stdin| stdin.write_all(diff.as_bytes()));
    let status = child.wait().context("waiting for delta")?;
    ensure!(status.success(), "delta failed ({status})");
    match sent {
        // Its pager was closed before the end.
        Err(e) if e.kind() == ErrorKind::BrokenPipe => {}
        sent => sent.context("sending the diff to delta")?,
    }
    Ok(true)
}

fn update(a: UpdateArgs, dry_run: bool) -> Result<ExitCode> {
    let templates = builtin()?;
    let engine = engine(&templates);
    let dir = a.dir.unwrap_or_else(here);
    let mut set = engine.parse_update_set(a.template.as_deref(), &dir, &a.set)?;
    let ask = is_interactive() && !a.no_tui;
    let only = a.template.as_deref();
    let mut plan = plan_update(&engine, &templates, &dir, only, &mut set, ask)?;
    // A dry run would throw the decisions away, so it lists the conflicts instead of asking.
    if ask && !dry_run && !plan.conflicts.is_empty() {
        let clean = plan
            .writes
            .keys()
            .filter(|path| !plan.conflicts.iter().any(|c| &c.conflict.path == *path))
            .count();
        let decisions = tui::resolve(plan.conflicts.clone(), plan.notes.clone(), clean)?;
        let decided = engine.plan_update_with(&dir, only, &set, &decisions)?;
        decided.ensure_same_files(&plan)?;
        plan = decided;
    }
    carry_out(&dir, &plan, dry_run)?;
    if plan.notes.iter().any(|n| n.kind == NoteKind::Conflict) {
        return Ok(ExitCode::from(1));
    }
    Ok(ExitCode::SUCCESS)
}

fn run_semver(command: SemverCommands, dry_run: bool) -> Result<ExitCode> {
    match command {
        SemverCommands::Bump(a) => {
            println!("{}", semver::bump(&semver::parse(&a.version)?, a.part)?);
        }
        SemverCommands::Compare(a) => {
            let order = semver::compare(&semver::parse(&a.a)?, &semver::parse(&a.b)?);
            println!("{}", format!("{order:?}").to_lowercase());
        }
        SemverCommands::Get(a) => {
            println!(
                "{}",
                semver::read_version(&a.dir.unwrap_or_else(|| ".".into()))?
            );
        }
        SemverCommands::CheckTag(a) => {
            match semver::check_tag(&a.dir.unwrap_or_else(|| ".".into())) {
                Ok(version) => println!("v{version}"),
                Err(e) if e.is::<semver::TagDrift>() => {
                    eprintln!("error: {e}");
                    return Ok(ExitCode::from(1));
                }
                Err(e) => return Err(e),
            }
        }
        SemverCommands::Set(a) => {
            let version = semver::parse(&a.version)?;
            let dir = a.dir.unwrap_or_else(here);
            if !dry_run {
                semver::write_version(&DISK, &dir, &version)?;
            } else {
                let dry = DryRun::new(&dir);
                semver::write_version(&dry, &dir, &version)?;
                preview(&dry)?;
                println!("would set the version to {version} (dry run, nothing changed)");
            }
        }
        SemverCommands::Release(a) => {
            let dir = a.dir.unwrap_or_else(|| ".".into());
            let dry = dry_run.then(|| DryRun::new(&dir));
            let version = semver::release(&dir, a.part, dry.as_ref())?;
            if let Some(dry) = &dry {
                preview(dry)?;
                let push = if a.push { " and push" } else { "" };
                println!("would release{push} v{version} (dry run, nothing changed)");
            } else if a.push {
                println!("v{version}");
                semver::push(&dir, &version)?;
                println!("pushed main and v{version} to origin");
            } else {
                println!("v{version}");
                println!("push with: git push origin main v{version}");
            }
        }
        SemverCommands::Check(a) => {
            if let Err(e) = semver::parse(&a.version) {
                eprintln!("error: {e:#}");
                return Ok(ExitCode::from(1));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn find<'a>(templates: &'a [Template], name: &str) -> Result<&'a Template> {
    templates
        .iter()
        .find(|t| t.name == name)
        .ok_or_else(|| anyhow::anyhow!("unknown template {name}"))
}

/// Plans the update. On a terminal, a template whose variables need values gets the form, and the
/// plan is tried again with the answers. If two templates keep undoing each other's value for a
/// variable (one asks again after the other answered it) it stops with an error instead of asking
/// in turn until the user cancels.
fn plan_update(
    engine: &Engine,
    templates: &[Template],
    dir: &Path,
    only: Option<&str>,
    set: &mut toml::Table,
    ask: bool,
) -> Result<Plan> {
    // Each variable a form gave a value, with the template whose form it was, in order.
    let mut answered = Vec::new();
    loop {
        match engine.plan_update_with(dir, only, set, &AllDecisions::new()) {
            Err(e) if ask => {
                let needs = e.downcast::<NeedsVars>()?;
                tui::check_clash(&answered, &needs.template, &needs.problems)?;
                let t = find(templates, &needs.template)?;
                let filled = tui::fill(t, needs.vars.clone(), dir)?;
                let given = tui::answers(&needs.vars, &needs.problems, filled);
                answered.extend(
                    given
                        .keys()
                        .map(|name| (name.clone(), needs.template.clone())),
                );
                set.extend(given);
            }
            plan => return plan,
        }
    }
}

/// Executes the plan, then reports each written file and each note. A dry run executes it in memory.
fn carry_out(dir: &Path, plan: &Plan, dry_run: bool) -> Result<()> {
    if dry_run {
        let dry = DryRun::new(dir);
        execute(&dry, dir, plan)?;
        preview(&dry)?;
    } else {
        execute(&DISK, dir, plan)?;
        for path in plan.writes.keys() {
            println!("wrote {path}");
        }
    }
    for note in &plan.notes {
        println!("{}", describe(note));
    }
    if dry_run {
        println!("dry run, nothing changed");
    }
    Ok(())
}

/// Shows what a dry run wrote: the diff, then the files.
fn preview(dry: &DryRun) -> Result<()> {
    let changes = dry.changes()?;
    let mut diff = String::new();
    // The lock holds every template's text, so its diff would bury the others.
    for c in changes.iter().filter(|c| c.path != LOCK_PATH) {
        diff += &git::diff(&c.path, ("a", "b"), c.before.as_deref(), Some(&c.after))?;
    }
    print_diff(&diff)?;
    for change in &changes {
        println!("would write {}", change.path);
    }
    Ok(())
}
