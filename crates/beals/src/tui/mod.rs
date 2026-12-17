//! Terminal screens: the apply form and the update resolver. The screens are state machines with no
//! terminal I/O; [`terminal`] runs one.

pub mod form;
pub mod terminal;

use std::path::Path;

use anyhow::{Result, bail};

use crate::template::Template;
use form::{Form, FormOutcome};

/// Shows the form for `template`'s variables, starting from `values`.
///
/// # Errors
///
/// Fails with "cancelled" if the user cancels, or if a `when` expression does not evaluate or the
/// terminal fails.
pub fn fill(template: &Template, values: toml::Table, dir: &Path) -> Result<toml::Table> {
    let mut form = Form::new(&template.name, &template.vars, values, dir)?;
    let outcome = terminal::run(&mut form, |form, key| form.key(key), |form, frame| form.render(frame))?;
    match outcome {
        FormOutcome::Done(values) => Ok(values),
        FormOutcome::Cancelled => bail!("cancelled"),
    }
}
