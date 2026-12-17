//! Terminal screens: the apply form and the update resolver. The screens are state machines with no
//! terminal I/O; [`terminal`] runs one.

pub mod form;
pub mod resolve;
pub mod terminal;

use std::path::Path;

use anyhow::{Result, bail};

use crate::engine::{AllDecisions, TemplateConflict};
use crate::merge::Note;
use crate::template::Template;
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
    let mut form = Form::new(&template.name, &template.vars, values, dir)?;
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

/// Shows the resolver for `conflicts`; `notes` fill its summary line.
///
/// # Errors
///
/// Fails with "cancelled" if the user cancels, or if the terminal fails.
pub fn resolve(conflicts: Vec<TemplateConflict>, notes: Vec<Note>) -> Result<AllDecisions> {
    let mut resolver = Resolver::new(conflicts, notes);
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
