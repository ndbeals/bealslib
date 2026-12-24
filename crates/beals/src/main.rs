//! `beals`: apply project templates and keep them up to date, and version and tag releases.

use std::io::{ErrorKind, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};
use beals::dry_run::DryRun;
use beals::engine::{AllDecisions, Answers, DISK, Engine, NeedsVars, Plan, execute};
use beals::git;
use beals::hooks::{self, AiHook};
use beals::list::table;
use beals::lock::LOCK_PATH;
use beals::merge::{Note, NoteKind};
use beals::project::{self, NAME_VAR, Place};
use beals::semver::{self, Part};
use beals::template::{Template, builtin};
use beals::tui::{self, diff::Sides, terminal::is_interactive};
use beals::upgrade_deps;
use ratatui::crossterm::queue;
use ratatui::crossterm::style::{
    Color, Print, PrintStyledContent, ResetColor, SetForegroundColor, Stylize,
};
use usage_rs::{Args, Cli, Subcommands};

/// Apply project templates and keep them up to date, and version and tag releases.
#[derive(Cli)]
#[usage(bin = "beals", version)]
struct Cli {
    /// Check and say what would change, but change nothing
    #[usage(short = 'n', long, global)]
    dry_run: bool,
    /// Show what would change, then ask before changing anything
    #[usage(long, global)]
    review: bool,
    #[usage(subcommand)]
    command: Commands,
}

/// What a command that writes does with its changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Write,
    DryRun,
    /// Show them like a dry run, and write them once the user agrees.
    Review,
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
    /// Work on the templates themselves, in the repository that holds them
    Template(TemplateArgs),
    /// Hooks for other tools to run
    Hooks(HooksArgs),
}

#[derive(Args)]
struct HooksArgs {
    #[usage(subcommand)]
    command: HooksCommands,
}

#[derive(Subcommands)]
enum HooksCommands {
    /// Hooks for AI coding tools, such as Claude Code
    Ai(AiHooksArgs),
}

#[derive(Args)]
struct AiHooksArgs {
    #[usage(subcommand)]
    command: AiHooksCommands,
}

#[derive(Subcommands)]
enum AiHooksCommands {
    /// Run a hook: its input comes on stdin, its answer goes to stdout
    Run(RunAiHookArgs),
}

#[derive(Args)]
struct RunAiHookArgs {
    /// The hook to run
    #[usage(value_enum)]
    name: AiHook,
}

#[derive(Args)]
struct TemplateArgs {
    #[usage(subcommand)]
    command: TemplateCommands,
}

#[derive(Subcommands)]
enum TemplateCommands {
    /// Move the versions the templates pin to the newest their rules allow, as one local commit
    UpgradeDeps(GetArgs),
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
    /// Template to apply, or several as `a,b`; without one (or as `list`) print the templates
    template: Option<String>,
    /// Project directory, created if needed (default: `.` if it is empty or a project, else a new
    /// folder with the project's name)
    dir: Option<PathBuf>,
    /// Set a template variable, or the `project_name`, as name=value; repeatable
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
    /// Set a template variable the update needs, or the `project_name`, as name=value; repeatable. It
    /// overrides a stored value in every selected template that declares the name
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
    /// Print the diff on a terminal too, instead of opening the viewer
    #[usage(long)]
    no_tui: bool,
}

fn main() -> ExitCode {
    run(Cli::parse()).unwrap_or_else(|e| {
        eprintln!("error: {e:#}");
        ExitCode::from(2)
    })
}

fn run(cli: Cli) -> Result<ExitCode> {
    let mode = match (cli.dry_run, cli.review) {
        (true, true) => bail!("--dry-run and --review exclude each other; pick one"),
        (true, false) => Mode::DryRun,
        (false, true) => Mode::Review,
        (false, false) => Mode::Write,
    };
    match cli.command {
        Commands::Apply(a) => apply(a, mode).map(|()| ExitCode::SUCCESS),
        Commands::Diff(a) => diff(a).map(|()| ExitCode::SUCCESS),
        Commands::Update(a) => update(a, mode),
        Commands::Semver(a) => run_semver(a.command, mode),
        Commands::Hooks(a) => Ok(run_hooks(a.command)),
        Commands::Template(a) => match a.command {
            TemplateCommands::UpgradeDeps(a) => upgrade_deps(a, mode),
        },
    }
}

fn run_hooks(command: HooksCommands) -> ExitCode {
    let HooksCommands::Ai(AiHooksArgs {
        command: AiHooksCommands::Run(a),
    }) = command;
    let answer = std::io::read_to_string(std::io::stdin())
        .context("reading stdin")
        .and_then(|input| hooks::run(a.name, &input));
    match answer {
        Ok(answer) => {
            if let Some(answer) = answer {
                println!("{answer}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            // Not main's 2: from a hook, that blocks the tool call.
            ExitCode::from(1)
        }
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

fn apply(a: ApplyArgs, mode: Mode) -> Result<()> {
    let templates = builtin()?;
    let engine = engine(&templates);
    match a.template.as_deref() {
        None | Some("list") => print!("{}", table(&templates)),
        Some(list) => {
            let selected = engine.selected(list)?;
            let ask = is_interactive() && !a.no_tui;
            let place = project::place(a.dir, &here())?;
            if !ask {
                let Place::Here(dir) = place else {
                    bail!(
                        "this folder is not empty and is no project; pass a folder, `.` for this one"
                    );
                };
                return carry_out(&dir, &engine.plan_apply(&dir, list, &a.set)?, mode);
            }
            let new = matches!(place, Place::NewIn(_));
            let (dir, name) = ask_place(&engine, list, place, &a.set)?;
            let mut answers = Answers::new();
            for t in selected {
                let values = engine.proposed_vars(&dir, list, &a.set, &answers)?;
                answers.push((t.name.clone(), tui::fill(t, values, &dir)?));
            }
            let plan = engine.plan_apply_vars(&dir, name, answers)?;
            if new {
                // The paths listed next are relative to it.
                println!("project folder: {}", full(&dir));
            }
            carry_out(&dir, &plan, mode)?;
        }
    }
    Ok(())
}

/// The folder to apply to, and the project's name if it is new: asked for, unless the lock has one.
fn ask_place(
    engine: &Engine,
    list: &str,
    place: Place,
    set: &[String],
) -> Result<(PathBuf, Option<String>)> {
    let given = project::given_name(set);
    let title = format!("{list}: project");
    match place {
        Place::Here(dir) => {
            // What would fail after the questions fails before them.
            engine.proposed_vars(&dir, list, set, &Answers::new())?;
            if engine.stored_name(&dir)?.is_some() {
                return Ok((dir, given.map(project::checked_name).transpose()?));
            }
            let about = format!("The project's name. It goes in {}", full(&dir));
            let folder = project::folder_name(&dir);
            let name = tui::ask_name(&title, &about, given.or(folder.as_deref()))?;
            Ok((dir, Some(name)))
        }
        Place::NewIn(parent) => {
            engine.proposed_vars(&parent, list, set, &Answers::new())?;
            let about = format!(
                "The project's name. It gets a new folder with this name in {}",
                full(&parent)
            );
            let name = tui::ask_name(&title, &about, given)?;
            let dir = project::new_folder(&parent, &name)?;
            Ok((dir, Some(name)))
        }
    }
}

/// `dir` as an absolute path, to show.
fn full(dir: &Path) -> String {
    let path = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    path.display().to_string()
}

fn diff(a: DiffArgs) -> Result<()> {
    let templates = builtin()?;
    let engine = engine(&templates);
    let dir = a.dir.unwrap_or_else(here);
    let only = a.template.as_deref();
    let (diff, notes, sides) = if a.mine {
        (engine.diff(&dir, only)?, Vec::new(), ("template", "yours"))
    } else {
        let (diff, notes) = engine.diff_update(&dir, only)?;
        (diff, notes, ("yours now", "after the update"))
    };
    if is_interactive() && !a.no_tui && !diff.is_empty() {
        tui::view(&diff, sides)?;
    } else {
        print_diff(&diff, sides)?;
    }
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

/// The sides of a diff of what a command would write.
const WRITES: Sides = ("yours now", "will be written");

/// Prints a patch: on a terminal through `delta` or else coloured, under a line that names its `sides`;
/// piped as it is.
fn print_diff(diff: &str, sides: Sides) -> Result<()> {
    let mut out = std::io::stdout().lock();
    if diff.is_empty() || !out.is_terminal() {
        out.write_all(diff.as_bytes())?;
        return Ok(());
    }
    let ctrl_c_ends_us = hold_ctrl_c()?;
    let old = format!("- {}", sides.0).dark_red();
    let new = format!("+ {}", sides.1).dark_green();
    // In delta's input, as its pager would hide what was printed before. It shows such a line as it is.
    let shown = delta(&format!("{old}   {new}\n\n{diff}"));
    ctrl_c_ends_us.store(true, Ordering::SeqCst);
    if shown? {
        return Ok(());
    }
    queue!(
        out,
        PrintStyledContent(old),
        Print("   "),
        PrintStyledContent(new),
        Print("\n\n")
    )?;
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

/// Makes Ctrl+C do nothing here until the returned flag is set, so that `delta`'s pager, which
/// outlives Ctrl+C, is not left behind. Programs we start still get it.
// shortcut: works once per process, as an earlier call's handler ends us; share the flag if a
// command ever shows two diffs.
fn hold_ctrl_c() -> Result<Arc<AtomicBool>> {
    use signal_hook::{consts::SIGINT, flag};
    let released = Arc::new(AtomicBool::new(false));
    #[cfg(not(windows))]
    flag::register_conditional_default(SIGINT, released.clone())?;
    // The default there would be `abort`; this is the exit code Windows gives (STATUS_CONTROL_C_EXIT).
    #[cfg(windows)]
    flag::register_conditional_shutdown(SIGINT, 0xC000_013A_u32 as i32, released.clone())?;
    Ok(released)
}

/// Shows `diff` through `delta`; false if it is not installed or `NO_COLOR` is set.
fn delta(diff: &str) -> Result<bool> {
    let Some(mut command) = tui::diff::delta_command() else {
        return Ok(false);
    };
    let mut child = match command.stdin(Stdio::piped()).spawn() {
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

fn update(a: UpdateArgs, mode: Mode) -> Result<ExitCode> {
    let templates = builtin()?;
    let engine = engine(&templates);
    let dir = a.dir.unwrap_or_else(here);
    let mut set = engine.parse_update_set(a.template.as_deref(), &dir, &a.set)?;
    let ask = is_interactive() && !a.no_tui;
    let only = a.template.as_deref();
    let mut plan = plan_update(&engine, &templates, &dir, only, &mut set, ask)?;
    // A dry run would throw the decisions away, so it lists the conflicts instead of asking.
    if ask && mode != Mode::DryRun && !plan.conflicts.is_empty() {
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
    carry_out(&dir, &plan, mode)?;
    if plan.notes.iter().any(|n| n.kind == NoteKind::Conflict) {
        return Ok(ExitCode::from(1));
    }
    Ok(ExitCode::SUCCESS)
}

/// Exits 1 if a tool was left out, also when others were upgraded.
fn upgrade_deps(a: GetArgs, mode: Mode) -> Result<ExitCode> {
    let dir = a.dir.unwrap_or_else(here);
    let prepared = upgrade_deps::prepare(&dir, env!("CARGO_PKG_VERSION"))?;
    if mode != Mode::Write {
        print_diff(&prepared.diff, WRITES)?;
    }
    for up in &prepared.upgraded {
        println!("{}: {} -> {}", up.tool, up.from, up.to);
    }
    for held in &prepared.held {
        println!("{}: {} held back by its rule", held.tool, held.to);
    }
    for (tool, reason) in &prepared.failed {
        eprintln!("left out {tool}: {reason}");
    }
    if prepared.commit.is_none() {
        println!("nothing to upgrade");
    } else if mode == Mode::DryRun {
        println!("dry run, nothing changed");
    } else {
        if mode == Mode::Review {
            approve("Commit these upgrades?")?;
        }
        upgrade_deps::land(&dir, &prepared)?;
        println!("committed {}", prepared.subject);
    }
    Ok(if prepared.failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn run_semver(command: SemverCommands, mode: Mode) -> Result<ExitCode> {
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
            if mode != Mode::Write {
                let dry = DryRun::new(&dir);
                semver::write_version(&dry, &dir, &version)?;
                preview(&dry)?;
                if mode == Mode::DryRun {
                    println!("would set the version to {version} (dry run, nothing changed)");
                    return Ok(ExitCode::SUCCESS);
                }
                approve(&format!("Set the version to {version}?"))?;
            }
            semver::write_version(&DISK, &dir, &version)?;
        }
        SemverCommands::Release(a) => {
            let dir = a.dir.unwrap_or_else(|| ".".into());
            if a.push {
                semver::ensure_not_behind(&dir)?;
            }
            let version = if mode == Mode::Write {
                semver::release(&dir, a.part)?
            } else {
                let rehearsal = semver::rehearse(&dir, a.part)?;
                let version = &rehearsal.version;
                print_diff(&rehearsal.diff, WRITES)?;
                for file in &rehearsal.files {
                    println!("would write {file}");
                }
                if mode == Mode::DryRun {
                    let push = if a.push { " and push" } else { "" };
                    println!("would release{push} v{version} (dry run, nothing changed)");
                    return Ok(ExitCode::SUCCESS);
                }
                let push = if a.push {
                    ", then push main and the tag to origin"
                } else {
                    ""
                };
                approve(&format!("Commit and tag v{version}{push}?"))?;
                semver::land(&dir, &rehearsal)?;
                rehearsal.version
            };
            if a.push {
                println!("v{version}");
                semver::push(&dir, &version)?;
                println!("pushed main and v{version} to origin");
            } else {
                println!("v{version}");
                println!("push with: git push --atomic origin main v{version}");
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
                if needs.problems.iter().any(|p| p.name == NAME_VAR) {
                    let folder = project::folder_name(dir);
                    let about = format!("The project's name, which {} now uses", needs.template);
                    let name = tui::ask_name("project", &about, folder.as_deref())?;
                    set.insert(NAME_VAR.to_owned(), name.into());
                    continue;
                }
                tui::check_clash(&answered, &needs.template, &needs.problems)?;
                let t = find(templates, &needs.template)?;
                let filled = tui::fill_update(t, needs.vars.clone(), dir)?;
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

/// Executes the plan, then reports each written file and each note. A dry run executes it in memory;
/// a review does that first, and the real thing once the user agrees.
fn carry_out(dir: &Path, plan: &Plan, mode: Mode) -> Result<()> {
    if mode != Mode::Write {
        let dry = DryRun::new(dir);
        execute(&dry, dir, plan)?;
        let changed = preview(&dry)?;
        print_notes(plan);
        if mode == Mode::DryRun {
            println!("dry run, nothing changed");
            return Ok(());
        }
        if !changed {
            println!("nothing to change");
            return Ok(());
        }
        approve("Write these changes?")?;
    }
    // After a review too: it checks again, so a file edited during the review is not overwritten.
    execute(&DISK, dir, plan)?;
    for path in plan.writes.keys() {
        println!("wrote {path}");
    }
    if mode == Mode::Write {
        print_notes(plan);
    }
    Ok(())
}

fn print_notes(plan: &Plan) {
    for note in &plan.notes {
        println!("{}", describe(note));
    }
}

/// Asks on the terminal; anything but yes is an error, so nothing after it runs.
fn approve(question: &str) -> Result<()> {
    ensure!(
        is_interactive(),
        "--review needs a terminal to ask on; nothing written"
    );
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    ensure!(
        matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"),
        "not approved; nothing written"
    );
    Ok(())
}

/// Shows what a dry run wrote: the diff, then the files. False if it changed nothing.
fn preview(dry: &DryRun) -> Result<bool> {
    let changes = dry.changes()?;
    let mut diff = String::new();
    // The lock holds every template's text, so its diff would bury the others.
    for c in changes.iter().filter(|c| c.path != LOCK_PATH) {
        diff += &git::diff(
            &c.path,
            ("project", "updated"),
            c.before.as_deref(),
            Some(&c.after),
        )?;
    }
    print_diff(&diff, WRITES)?;
    for change in &changes {
        println!("would write {}", change.path);
    }
    Ok(!changes.is_empty())
}
