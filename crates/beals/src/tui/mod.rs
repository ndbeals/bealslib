//! Terminal screens: the apply form, the update resolver and the diff viewer. The screens are state machines with no
//! terminal I/O; [`terminal`] runs one.

pub mod diff;
pub mod form;
pub mod resolve;
pub mod terminal;

use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::engine::{AllDecisions, TemplateConflict};
use crate::merge::Note;
use crate::project::{self, NAME_VAR};
use crate::template::Template;
use crate::vars::{Problem, Var};
use form::{Form, FormOutcome};
use resolve::{ResolveOutcome, Resolver};

/// Shows the form for `template`'s variables, starting from `values`; a template with none gets no
/// form.
///
/// # Errors
///
/// Fails with "cancelled" if the user cancels, or if a `when` expression does not evaluate or the
/// terminal fails.
pub fn fill(template: &Template, values: toml::Table, dir: &Path) -> Result<toml::Table> {
    if template.vars.is_empty() {
        // Nothing to ask: no screen.
        return Ok(values);
    }
    fill_vars(&template.name, &template.vars, values, dir, Vec::new())
}

/// [`fill`] for `update`: without the variables that only `apply` uses.
///
/// # Errors
///
/// As [`fill`].
pub fn fill_update(template: &Template, values: toml::Table, dir: &Path) -> Result<toml::Table> {
    let names = template.vars.iter().map(|var| var.name.clone());
    let hidden = names.filter(|name| template.apply_only(name)).collect();
    fill_vars(&template.name, &template.vars, values, dir, hidden)
}

/// Asks for the project's name; `initial` can be an invalid one, to be edited.
///
/// # Errors
///
/// As [`fill`].
pub fn ask_name(title: &str, description: &str, initial: Option<&str>) -> Result<String> {
    let vars = [project::name_var(description, initial)];
    let values = initial
        .map(|name| (NAME_VAR.to_owned(), name.into()))
        .into_iter()
        .collect();
    let filled = fill_vars(title, &vars, values, Path::new("."), Vec::new())?;
    let name = filled.get(NAME_VAR).and_then(toml::Value::as_str);
    Ok(name.context("no name")?.to_owned())
}

fn fill_vars(
    title: &str,
    vars: &[Var],
    values: toml::Table,
    dir: &Path,
    hidden: Vec<String>,
) -> Result<toml::Table> {
    let mut form = Form::new(title, vars, values, dir)?.without(hidden);
    let outcome = terminal::run(
        &mut form,
        |form, key| form.key(key),
        |form, frame| form.render(frame),
    )?;
    match outcome {
        FormOutcome::Done(values) => Ok(values),
        FormOutcome::Cancelled => bail!("cancelled"),
    }
}

/// Shows the resolver for `conflicts`; `notes` and `clean_merges` fill its summary line.
///
/// # Errors
///
/// Fails with "cancelled" if the user cancels, or if the terminal fails.
pub fn resolve(
    conflicts: Vec<TemplateConflict>,
    notes: Vec<Note>,
    clean_merges: usize,
) -> Result<AllDecisions> {
    let mut resolver = Resolver::new(conflicts, notes).with_clean_merges(clean_merges);
    let outcome = terminal::run(
        &mut resolver,
        |r, key| r.key(key),
        |r, frame| r.render(frame),
    )?;
    match outcome {
        ResolveOutcome::Done(decisions) => Ok(decisions),
        ResolveOutcome::Cancelled => bail!("cancelled"),
    }
}

/// Shows the patch `diff` file by file, under a line that names its `sides`, until the user closes the viewer.
///
/// # Errors
///
/// Fails if the terminal does. An error of `delta` shows in the viewer.
pub fn view(diff: &str, sides: diff::Sides) -> Result<()> {
    let files = diff::files(diff)
        .into_iter()
        .map(|(name, patch)| (name, patch.to_owned()))
        .collect();
    terminal::run(
        &mut diff::Viewer::new(files, diff::coloured, sides),
        |viewer, key| viewer.key(key),
        |viewer, frame| viewer.render(frame),
    )
}

/// What a filled form adds to `--set`: the variables that were asked for (`problems`) and any other
/// the person changed from what `asked` showed, not every value in the form.
#[must_use]
pub fn answers(asked: &toml::Table, problems: &[Problem], filled: toml::Table) -> toml::Table {
    filled
        .into_iter()
        .filter(|(name, value)| {
            problems.iter().any(|p| &p.name == name) || asked.get(name) != Some(value)
        })
        .collect()
}

/// Fails if `template` asks again for a variable it already answered, after another template
/// answered it in between. `answered` lists, in order, each variable a form gave a value and the
/// template whose form it was. Two templates whose schemas share no value would otherwise take
/// turns undoing each other's answer until the user cancels; a template asked once, or again with
/// nobody in between, is no clash (one value may fit both).
///
/// # Errors
///
/// Names the variable, both templates and the problem's own text.
pub fn check_clash(
    answered: &[(String, String)],
    template: &str,
    problems: &[Problem],
) -> Result<()> {
    for problem in problems {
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
