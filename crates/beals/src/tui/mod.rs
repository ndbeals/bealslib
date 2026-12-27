//! Terminal screens: the template picker, the form, the review, the update resolver and the diff viewer. The screens are state machines with no
//! terminal I/O; [`terminal`] runs one.

pub mod diff;
pub mod form;
mod look;
pub mod pick;
pub mod resolve;
pub mod review;
pub mod terminal;

use anyhow::{Result, bail};

use crate::dry_run;
use crate::engine::{AllDecisions, TemplateConflict};
use crate::flow::{Ask, Filled, Head, Offer, Questions, Review, Verdict};
use crate::merge::Note;
use form::{Form, FormOutcome};
use pick::{PickOutcome, Picker};
use resolve::{ResolveOutcome, Resolver};
use review::{ReviewOutcome, Reviewer};

/// The sides of a diff of what a command would write.
pub const WRITES: diff::Sides = ("yours now", "will be written");

/// Asks on the terminal, one screen at a time.
pub struct Screens;

impl Ask for Screens {
    fn pick(&self, head: &Head, offers: &[Offer], chosen: &[String]) -> Result<Vec<String>> {
        let outcome = terminal::run(
            &mut Picker::new(head, offers, chosen),
            |picker, key| picker.key(key),
            |picker, frame| picker.render(frame),
        )?;
        match outcome {
            PickOutcome::Done(names) => Ok(names),
            PickOutcome::Cancelled => bail!("cancelled"),
        }
    }

    fn fill(&self, questions: Questions) -> Result<Filled> {
        let mut form = Form::new(questions)?;
        let outcome = terminal::run(
            &mut form,
            |form, key| form.key(key),
            |form, frame| form.render(frame),
        )?;
        match outcome {
            FormOutcome::Done(values, typed) => Ok(Filled::Next(values, typed)),
            FormOutcome::Back(typed) => Ok(Filled::Back(typed)),
            FormOutcome::Cancelled => bail!("cancelled"),
        }
    }

    fn confirm(&self, review: &Review) -> Result<Verdict> {
        let mut reviewer = Reviewer::new(review);
        loop {
            let outcome = terminal::run(
                &mut reviewer,
                |reviewer, key| reviewer.key(key),
                |reviewer, frame| reviewer.render(frame),
            )?;
            match outcome {
                ReviewOutcome::Verdict(verdict) => return Ok(verdict),
                ReviewOutcome::Diff => view(&dry_run::diff(&review.changes)?, WRITES)?,
                ReviewOutcome::Cancelled => bail!("cancelled"),
            }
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
