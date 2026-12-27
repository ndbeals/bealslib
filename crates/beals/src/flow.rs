//! From the arguments of `apply` and `update` to a finished plan, asking the user what it needs on the way.
//! Nothing is written here.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::engine::{AllDecisions, Answers, Engine, NeedsVars, Plan, TemplateConflict};
use crate::merge::Note;
use crate::project::{self, NAME_VAR, Place};
use crate::vars::{self, Var};

/// Variables to ask for, as one form.
pub struct Questions<'a> {
    pub title: &'a str,
    pub vars: &'a [Var],
    /// The names of those that are not asked for. They keep their values, valid or not.
    pub hidden: Vec<String>,
    /// What the form starts from: some can be missing or invalid.
    pub values: toml::Table,
    /// The project, which `when` and `default_expr` look at.
    pub dir: &'a Path,
}

/// Whoever answers the questions. An error, also for a user who cancels, ends the command.
pub trait Ask {
    /// All of `questions.values` with the answers over them, valid for each variable that is shown.
    ///
    /// # Errors
    ///
    /// Fails with "cancelled" if the user cancels, or if the questions cannot be shown.
    fn fill(&self, questions: Questions) -> Result<toml::Table>;

    /// What to do with `conflicts`; one left out stays a conflict. `notes` and the number of files
    /// that merge without one are only to show.
    ///
    /// # Errors
    ///
    /// As [`Ask::fill`].
    fn decide(
        &self,
        conflicts: &[TemplateConflict],
        notes: &[Note],
        clean_merges: usize,
    ) -> Result<AllDecisions>;
}

/// What `apply` will do.
#[derive(Debug)]
pub struct Applying {
    pub dir: PathBuf,
    /// Whether `dir` is a new folder that the project's name chose. It is not made yet.
    pub new: bool,
    pub plan: Plan,
}

/// Plans applying the templates in `list` to `dir`, or without one to where [`project::place`] says for
/// `current`. With `ask` it asks for the project's name, unless the lock has one, and then for each
/// template's variables; without, `set` and the defaults have to do.
///
/// # Errors
///
/// Fails as [`Engine::plan_apply`] does, before the first question where it can; if a question does; if
/// a new project's folder is taken; or if the project needs a new folder and there is no `ask`.
pub fn apply(
    engine: &Engine,
    list: &str,
    dir: Option<PathBuf>,
    current: &Path,
    set: &[String],
    ask: Option<&dyn Ask>,
) -> Result<Applying> {
    let selected = engine.selected(list)?;
    let place = project::place(dir, current)?;
    let Some(ask) = ask else {
        let Place::Here(dir) = place else {
            bail!("this folder is not empty and is no project; pass a folder, `.` for this one");
        };
        let plan = engine.plan_apply(&dir, list, set)?;
        return Ok(Applying {
            dir,
            new: false,
            plan,
        });
    };
    let new = matches!(place, Place::NewIn(_));
    let (dir, name) = ask_place(engine, list, place, set, ask)?;
    let mut answers = Answers::new();
    for t in selected {
        let mut values = engine.proposed_vars(&dir, list, set, &answers)?.values;
        if !t.vars.is_empty() {
            values = ask.fill(Questions {
                title: &t.name,
                vars: &t.vars,
                hidden: Vec::new(),
                values,
                dir: &dir,
            })?;
        }
        answers.push((t.name.clone(), values));
    }
    let plan = engine.plan_apply_vars(&dir, name, answers)?;
    Ok(Applying { dir, new, plan })
}

/// The folder to apply to, and the project's name if it is new: asked for, unless the lock has one.
fn ask_place(
    engine: &Engine,
    list: &str,
    place: Place,
    set: &[String],
    ask: &dyn Ask,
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
            let about = format!(
                "The project's name. It goes in {}",
                project::full_path(&dir)
            );
            let folder = project::folder_name(&dir);
            let name = ask_name(ask, &title, &about, given.or(folder.as_deref()))?;
            Ok((dir, Some(name)))
        }
        Place::NewIn(parent) => {
            engine.proposed_vars(&parent, list, set, &Answers::new())?;
            let about = format!(
                "The project's name. It gets a new folder with this name in {}",
                project::full_path(&parent)
            );
            let name = ask_name(ask, &title, &about, given)?;
            let dir = project::new_folder(&parent, &name)?;
            Ok((dir, Some(name)))
        }
    }
}

/// Asks for the project's name; `initial` can be an invalid one, to be edited.
fn ask_name(ask: &dyn Ask, title: &str, about: &str, initial: Option<&str>) -> Result<String> {
    let filled = ask.fill(Questions {
        title,
        vars: &[project::name_var(about, initial)],
        hidden: Vec::new(),
        values: initial
            .map(|name| (NAME_VAR.to_owned(), name.into()))
            .into_iter()
            .collect(),
        dir: Path::new("."),
    })?;
    let name = filled.get(NAME_VAR).and_then(toml::Value::as_str);
    Ok(name.context("no name")?.to_owned())
}

/// Plans the update of the project in `dir` (or just of the template `only`), with the `name=value` pairs
/// in `set` over the stored values. With `ask` it asks for the values that are missing or invalid, and
/// then what to do with the conflicts. A `dry_run` would throw those decisions away, so it leaves the
/// conflicts in the plan instead.
///
/// # Errors
///
/// Fails as [`Engine::plan_update_with`] does; before that if a pair in `set` is malformed, or for a variable
/// that no selected template declares or that only `apply` uses, or its value is invalid; if a question
/// does; if two templates keep undoing each other's value for a variable; or if a file changed while the
/// user decided.
pub fn update(
    engine: &Engine,
    dir: &Path,
    only: Option<&str>,
    set: &[String],
    ask: Option<&dyn Ask>,
    dry_run: bool,
) -> Result<Plan> {
    let mut set = engine.parse_update_set(only, dir, set)?;
    let undecided = AllDecisions::new();
    let Some(ask) = ask else {
        return engine.plan_update_with(dir, only, &set, &undecided);
    };
    // Each variable a form gave a value, with the template whose form it was, in order.
    let mut answered = Vec::new();
    let plan = loop {
        match engine.plan_update_with(dir, only, &set, &undecided) {
            Ok(plan) => break plan,
            Err(e) => {
                let needs = e.downcast::<NeedsVars>()?;
                set.extend(ask_needed(engine, dir, &needs, &mut answered, ask)?);
            }
        }
    };
    if dry_run || plan.conflicts.is_empty() {
        return Ok(plan);
    }
    let clean = plan
        .writes
        .keys()
        .filter(|path| !plan.conflicts.iter().any(|c| &c.conflict.path == *path))
        .count();
    let decisions = ask.decide(&plan.conflicts, &plan.notes, clean)?;
    let decided = engine.plan_update_with(dir, only, &set, &decisions)?;
    decided.ensure_same_files(&plan)?;
    Ok(decided)
}

/// Asks for what `needs` lacks. Returns what that adds to `--set`.
fn ask_needed(
    engine: &Engine,
    dir: &Path,
    needs: &NeedsVars,
    answered: &mut Vec<(String, String)>,
    ask: &dyn Ask,
) -> Result<toml::Table> {
    if needs.problems.iter().any(|p| p.name == NAME_VAR) {
        let folder = project::folder_name(dir);
        let about = format!("The project's name, which {} now uses", needs.template);
        let name = ask_name(ask, "project", &about, folder.as_deref())?;
        return Ok(toml::Table::from_iter([(NAME_VAR.to_owned(), name.into())]));
    }
    check_clash(answered, needs)?;
    let t = engine.find(&needs.template)?;
    let names = t.vars.iter().map(|var| var.name.clone());
    let mut given = ask.fill(Questions {
        title: &t.name,
        vars: &t.vars,
        hidden: names.filter(|name| t.apply_only(name)).collect(),
        values: needs.vars.clone(),
        dir,
    })?;
    // One left as it was, or hidden in the end, is no answer for the other templates.
    let mut hidden = Vec::new();
    for var in &t.vars {
        if !vars::is_visible(var, &given, dir)? {
            hidden.push(var.name.as_str());
        }
    }
    given.retain(|name, value| needs.vars.get(name) != Some(value) && !hidden.contains(&name));
    answered.extend(given.keys().map(|name| (name.clone(), t.name.clone())));
    Ok(given)
}

/// Fails if a template asks again for a variable it already answered, after another template answered it
/// in between. Two templates whose schemas share no value would otherwise take turns undoing each
/// other's answer until the user cancels; a template asked once is no clash (one value may fit both).
fn check_clash(answered: &[(String, String)], needs: &NeedsVars) -> Result<()> {
    let template = &needs.template;
    for problem in &needs.problems {
        let mine = answered
            .iter()
            .rposition(|(name, by)| *name == problem.name && by == template);
        let other = mine.and_then(|at| {
            answered[at..]
                .iter()
                .find(|(name, by)| *name == problem.name && by != template)
        });
        if let Some((_, other)) = other {
            bail!(
                "variable {}: {template} and {other} keep undoing each other's value ({})",
                problem.name,
                problem.message
            );
        }
    }
    Ok(())
}
