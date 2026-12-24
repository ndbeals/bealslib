//! Terminal screens: the apply form, the update resolver and the diff viewer. The screens are state machines with no
//! terminal I/O; [`terminal`] runs one.

pub mod diff;
pub mod form;
pub mod resolve;
pub mod terminal;

use anyhow::{Result, bail};

use crate::engine::{AllDecisions, TemplateConflict};
use crate::flow::{Ask, Questions};
use crate::merge::Note;
use form::{Form, FormOutcome};
use resolve::{ResolveOutcome, Resolver};

/// Asks on the terminal, one screen at a time.
pub struct Screens;

impl Ask for Screens {
    fn fill(&self, questions: Questions) -> Result<toml::Table> {
        let Questions {
            title,
            vars,
            hidden,
            values,
            dir,
        } = questions;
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

    fn decide(
        &self,
        conflicts: &[TemplateConflict],
        notes: &[Note],
        clean_merges: usize,
    ) -> Result<AllDecisions> {
        let mut resolver =
            Resolver::new(conflicts.to_vec(), notes.to_vec()).with_clean_merges(clean_merges);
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
