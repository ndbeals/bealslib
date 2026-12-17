//! `beals`: apply project templates and keep them up to date.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Result;
use beals::engine::{AllDecisions, Engine, Plan, execute};
use beals::merge::NoteKind;
use beals::list::table;
use beals::template::builtin;
use usage_rs::{Args, Cli, Subcommands};

/// Apply project templates and keep them up to date.
#[derive(Cli)]
#[usage(bin = "beals", version)]
struct Cli {
    #[usage(subcommand)]
    command: Commands,
}

#[derive(Subcommands)]
enum Commands {
    /// Add a template to a project, never changing what is already there
    Apply(ApplyArgs),
    /// Show how the project differs from its templates
    Diff(ProjectArgs),
    /// Merge template changes into the project
    Update(UpdateArgs),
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
    /// Set a template variable the update needs, as name=value; repeatable
    #[usage(long)]
    set: Vec<String>,
    /// Never ask questions on a terminal; list conflicts as markers and notes
    #[usage(long)]
    no_tui: bool,
}

#[derive(Args)]
struct ProjectArgs {
    /// Project directory (default: `.`)
    dir: Option<PathBuf>,
    /// Only this applied template
    #[usage(long)]
    template: Option<String>,
}

fn main() -> ExitCode {
    run(Cli::parse().command).unwrap_or_else(|e| {
        eprintln!("error: {e:#}");
        ExitCode::from(2)
    })
}

fn run(command: Commands) -> Result<ExitCode> {
    let templates = builtin()?;
    let engine = Engine {
        templates: &templates,
        version: env!("CARGO_PKG_VERSION"),
    };
    let here = || PathBuf::from(".");
    match command {
        Commands::Apply(a) => {
            match a.template.as_deref() {
                None | Some("list") => print!("{}", table(&templates)),
                Some(template) => {
                    let dir = a.dir.unwrap_or_else(here);
                    carry_out(&dir, &engine.plan_apply(&dir, template, &a.set)?)?;
                }
            }
        }
        Commands::Diff(a) => {
            let dir = a.dir.unwrap_or_else(here);
            let diff = engine.diff(&dir, a.template.as_deref())?;
            std::io::stdout().write_all(diff.as_bytes())?;
        }
        Commands::Update(a) => {
            let dir = a.dir.unwrap_or_else(here);
            let set = engine.parse_update_set(a.template.as_deref(), &dir, &a.set)?;
            let plan = engine.plan_update_with(&dir, a.template.as_deref(), &set, &AllDecisions::new())?;
            carry_out(&dir, &plan)?;
            if plan.notes.iter().any(|n| n.kind == NoteKind::Conflict) {
                return Ok(ExitCode::from(1));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Executes the plan, then reports each written file and each note.
fn carry_out(dir: &Path, plan: &Plan) -> Result<()> {
    execute(dir, plan)?;
    for path in plan.writes.keys() {
        println!("wrote {path}");
    }
    for note in &plan.notes {
        let kind = format!("{:?}", note.kind).to_lowercase();
        println!("{kind} {}: {}", note.path, note.detail);
    }
    Ok(())
}
