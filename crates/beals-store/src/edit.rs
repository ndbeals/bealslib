//! Changes made through the store: edits, undo and redo, new files and restored backups.
//!
//! Each works like this, up to [`ATTEMPTS`] times:
//!
//! 1. Look at the files again, so a hand edit made just before is an undo step of its own.
//! 2. Work out what to change on top of what the files hold now. A file with an error is refused.
//! 3. Write the files (`save.rs`). Only then does the change count, and go in the history.
//!
//! If a file was edited by hand between the look and the write, what was written is put back and all of it starts again.
//! An edit's change is a closure that runs once, so what it changed is then merged into the files as they are now, by the
//! rules of [`beals_config::merge`].

use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::time::SystemTime;

use beals_config::{ConfigFile, normalize};
use beals_files::Fs;

use crate::files::{Files, first_problem};
use crate::save::{Failure, Order, Write, not_ours};
use crate::store::{Store, StoreError};

/// How often a change is started again when a file was edited by hand under it.
const ATTEMPTS: usize = 3;

/// What an edit is called, and what it is in the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// What the user sees for the undo step.
    pub label: String,
    /// What the edit is about, or who made it. [`Store::undo`] and [`Store::redo`] give it back, and
    /// [`StepKind::Merge`] goes by it.
    pub target: Option<String>,
    pub step: StepKind,
}

impl Edit {
    /// An undo step of its own, without a target.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Edit {
        Edit {
            label: label.into(),
            target: None,
            step: StepKind::New,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StepKind {
    /// A step of its own.
    #[default]
    New,
    /// For the saves of one drag or of typing: it goes into the newest step if that was a `Merge` with the same target
    /// and nothing else changed since.
    Merge,
    /// No step, and redo stays: for what isn't the user's to undo, such as a login.
    None,
}

/// A step that was undone or redone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepInfo {
    pub label: String,
    /// The [`Edit::target`]. `None` for a hand edit.
    pub target: Option<String>,
}

/// What [`Store::restore`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restored {
    /// Nothing: the file holds the backup's bytes.
    Same,
    /// The file has the backup's text. There's no undo step, because no value changed, or because the file couldn't
    /// be used since the start and its old value isn't known.
    WithoutStep,
    Step,
}

/// Why a change is carried over to other files.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Carry {
    /// An edit, after a hand edit got in its way.
    Edit,
    /// Undo or redo.
    Step,
}

fn changed_again() -> StoreError {
    StoreError::Invalid(
        "the files kept changing while the change was made, so it wasn't: try again".to_owned(),
    )
}

impl<F: Fs> Store<F> {
    /// Makes an edit: `change` gets the value of every file in use, and what it changed is saved before this returns, in
    /// all of its files or in none. Says whether anything changed.
    ///
    /// `change` runs at most once, after a new look at the files. A file it adds is made, one it removes is deleted (after
    /// a backup). For a value that a window loaded earlier and now wants to save, use [`beals_config::rebase`] in it.
    ///
    /// # Errors
    ///
    /// Nothing has changed then, but for a [`StoreError::Save`] that says so.
    ///
    /// - [`StoreError::Invalid`]: `change` failed, the name of a new file isn't one of the app's, or the files kept
    ///   changing by hand.
    /// - [`StoreError::Refused`]: a file that it changes has an error or can't be read (see [`Store::refusal`]), or is
    ///   laid out in a way that can't be patched.
    /// - [`StoreError::Save`]: a file couldn't be backed up or written.
    pub fn edit(
        &mut self,
        edit: &Edit,
        change: impl FnOnce(&mut Files) -> Result<(), String>,
        now: SystemTime,
    ) -> Result<bool, StoreError> {
        let mut change = Some(change);
        // What the change was run on, and what it made of it.
        let mut first: Option<(Arc<Files>, Files)> = None;
        for _ in 0..ATTEMPTS {
            self.rescan();
            let before = self.files();
            let wanted = match (change.take(), &first) {
                (Some(change), _) => {
                    let mut files = Files::clone(&before);
                    change(&mut files).map_err(StoreError::Invalid)?;
                    first = Some((before.clone(), files.clone()));
                    files
                }
                (None, Some((was, wanted))) => self.carry(was, wanted, Carry::Edit)?.0,
                (None, None) => return Err(changed_again()),
            };
            let scope = before.changed(&wanted);
            if scope.is_empty() {
                return Ok(false);
            }
            if let Some(mut late) = self.save(&scope, &wanted, Order::Forward, now)? {
                if edit.step == StepKind::None {
                    late.extend(scope);
                }
                self.take_in(&late, Some(edit));
                self.report();
                return Ok(true);
            }
        }
        Err(changed_again())
    }

    /// Undoes the newest step, or gives `None` if there's nothing to undo.
    ///
    /// Only what the step changed goes back, on top of what the files hold now: what somebody changed since stays, field
    /// by field, and so do comments. A file that the step deleted and that has come back by hand stays too.
    ///
    /// # Errors
    ///
    /// As [`Store::edit`]. Nothing has changed then, the history included. [`Store::skip`] drops a step that can't
    /// be undone.
    pub fn undo(&mut self, now: SystemTime) -> Result<Option<StepInfo>, StoreError> {
        self.step(Order::Reverse, now)
    }

    /// Redoes the newest undone step, or gives `None` if there's none.
    ///
    /// # Errors
    ///
    /// As [`Store::undo`].
    pub fn redo(&mut self, now: SystemTime) -> Result<Option<StepInfo>, StoreError> {
        self.step(Order::Forward, now)
    }

    /// Drops the newest undo step without undoing it, for one that can't be undone, so the older ones can be reached. Says
    /// what it was called.
    pub fn skip(&mut self) -> Option<String> {
        self.history.skip()
    }

    /// Ends the merging of [`StepKind::Merge`]: the next edit is a step of its own.
    pub fn end_merge(&mut self) {
        self.history.close();
    }

    /// Makes the file `name` if it isn't there, and says whether it did: a default profile at the start, say. It's no
    /// undo step. While the file holds exactly what this wrote, undo treats it as missing.
    ///
    /// # Errors
    ///
    /// As [`Store::edit`]. Also refused if the file's folder can't be listed, since it could be there then.
    pub fn create<T: ConfigFile>(
        &mut self,
        name: &str,
        value: &T,
        now: SystemTime,
    ) -> Result<bool, StoreError> {
        let mut files = Files::default();
        files.set(name, value).map_err(StoreError::Invalid)?;
        for _ in 0..ATTEMPTS {
            self.rescan();
            let known = self.slots.get(name);
            if known.is_some_and(|slot| slot.file.was_there()) {
                return Ok(false);
            }
            self.check(&BTreeSet::from([name.to_owned()]))?;
            if !self.is_listed(name) {
                return Err(StoreError::Refused {
                    file: name.to_owned(),
                    reason: "its folder can't be listed".to_owned(),
                });
            }
            self.can_make(name)?;
            let path = match known {
                Some(slot) => slot.path.clone(),
                None => {
                    self.new_slot(name, false)
                        .ok_or_else(|| not_ours(name))?
                        .path
                }
            };
            let text = value.patch("").map_err(|_| {
                StoreError::Invalid(format!(
                    "{name} can't be saved: its value can't be written as a file"
                ))
            })?;
            let write = Write {
                name: name.to_owned(),
                path,
                expected: None,
                new: Some(text.into_bytes()),
                is_private: known.is_some_and(|slot| slot.is_private),
                backs_up_always: false,
                is_made: true,
            };
            match self.execute(&[write], now) {
                Ok(mut late) => {
                    late.insert(name.to_owned());
                    self.take_in(&late, None);
                    self.report();
                    return Ok(true);
                }
                Err(Failure::Changed) => {}
                Err(Failure::Error(e)) => return Err(e),
            }
        }
        Err(changed_again())
    }

    /// Puts the backup called `backup` (from [`Store::backups`]) in place of its file, as the undo step `label`. The file as
    /// it is now is backed up first.
    ///
    /// # Errors
    ///
    /// As [`Store::edit`], but a file with an error can be replaced. [`StoreError::Invalid`] too if there's no such backup,
    /// or it has an error itself.
    pub fn restore(
        &mut self,
        backup: &str,
        label: &str,
        now: SystemTime,
    ) -> Result<Restored, StoreError> {
        let no_such = || StoreError::Invalid(format!("there's no backup called {backup}"));
        let failed = |source: io::Error| StoreError::Save {
            file: backup.to_owned(),
            source,
        };
        let listed = self.backups().map_err(failed)?;
        let found = listed.into_iter().find(|(name, ..)| name == backup);
        let name = found.ok_or_else(no_such)?.1.file;
        // Read before the current file is backed up, which can remove the oldest backups.
        let bytes = self
            .fs
            .read(&self.backups.path_of(backup))
            .map_err(failed)?;
        let bytes = bytes.ok_or_else(no_such)?;
        let edit = Edit::new(label);
        for _ in 0..ATTEMPTS {
            self.rescan();
            if let Some(problem) = self.status().problems.iter().find(|p| p.is_whole_folder()) {
                return Err(StoreError::Refused {
                    file: name,
                    reason: problem.to_string(),
                });
            }
            let new;
            let slot = match self.slots.get(&name) {
                Some(slot) => slot,
                None => {
                    new = self.new_slot(&name, false).ok_or_else(no_such)?;
                    &new
                }
            };
            let text = std::str::from_utf8(&bytes).map_err(|_| "it isn't UTF-8 text".to_owned());
            let read = text
                .and_then(|text| (slot.kind.read)(&normalize(text)).map_err(|p| first_problem(&p)));
            if let Err(problem) = read {
                return Err(StoreError::Invalid(format!(
                    "the backup {backup} has an error, so {name} stays as it is: {problem}"
                )));
            }
            let expected = slot.file.raw.clone();
            if expected.as_ref() == Some(&bytes) {
                return Ok(Restored::Same);
            }
            let write = Write {
                name: name.clone(),
                path: slot.path.clone(),
                new: Some(bytes.clone()),
                is_private: slot.is_private,
                backs_up_always: true,
                is_made: false,
                expected,
            };
            if write.expected.is_none() {
                self.can_make(&name)?;
            }
            match self.execute(&[write], now) {
                Ok(late) => {
                    let is_step = self.take_in(&late, Some(&edit));
                    self.report();
                    return Ok(if is_step {
                        Restored::Step
                    } else {
                        Restored::WithoutStep
                    });
                }
                Err(Failure::Changed) => {}
                Err(Failure::Error(e)) => return Err(e),
            }
        }
        Err(changed_again())
    }

    // ---- How ----

    fn step(&mut self, order: Order, now: SystemTime) -> Result<Option<StepInfo>, StoreError> {
        for _ in 0..ATTEMPTS {
            self.rescan();
            let next = match order {
                Order::Reverse => self.history.next_undo(),
                Order::Forward => self.history.next_redo(),
            };
            let Some(step) = next else {
                return Ok(None);
            };
            let info = StepInfo {
                label: step.label.clone(),
                target: step.target.clone(),
            };
            let (from, to) = match order {
                Order::Reverse => (step.after.clone(), step.before.clone()),
                Order::Forward => (step.before.clone(), step.after.clone()),
            };
            let (wanted, scope) = self.carry(&from, &to, Carry::Step)?;
            if let Some(mut late) = self.save(&scope, &wanted, order, now)? {
                late.extend(scope);
                self.take_in(&late, None);
                match order {
                    Order::Reverse => self.history.undone(),
                    Order::Forward => self.history.redone(),
                }
                self.report();
                return Ok(Some(info));
            }
        }
        Err(changed_again())
    }

    /// Checks and writes the files in `scope`. `None` if a file was edited by hand meanwhile.
    fn save(
        &mut self,
        scope: &BTreeSet<String>,
        wanted: &Files,
        order: Order,
        now: SystemTime,
    ) -> Result<Option<BTreeSet<String>>, StoreError> {
        self.check(scope)?;
        let writes = self.plan(scope, wanted, order)?;
        match self.execute(&writes, now) {
            Ok(late) => Ok(Some(late)),
            Err(Failure::Changed) => Ok(None),
            Err(Failure::Error(e)) => Err(e),
        }
    }

    /// Whether every file in `names` can be changed now.
    fn check(&self, names: &BTreeSet<String>) -> Result<(), StoreError> {
        for name in names {
            if let Some(reason) = self.refusal(name) {
                return Err(StoreError::Refused {
                    file: name.clone(),
                    reason,
                });
            }
        }
        Ok(())
    }

    /// What changed from `from` to `to`, on top of the files in use, and the names of the files that this is about.
    fn carry(
        &self,
        from: &Files,
        to: &Files,
        why: Carry,
    ) -> Result<(Files, BTreeSet<String>), StoreError> {
        let current = self.files();
        let mut files = Files::clone(&current);
        let mut scope = BTreeSet::new();
        for name in from.changed(to) {
            let is_made = |name: &str| self.slots.get(name).is_some_and(|slot| slot.is_made());
            let now = current.value(&name);
            // A file the program made itself doesn't count for a step: no step made it.
            let now = now.filter(|_| why == Carry::Edit || !is_made(&name));
            let clash = |what: &str| {
                StoreError::Invalid(format!(
                    "{name} was {what} by hand while the change was made"
                ))
            };
            let value = match (from.value(&name), to.value(&name), now) {
                (Some(was), Some(wanted), Some(now)) if was == now => Some(wanted.clone()),
                (Some(was), Some(wanted), Some(now)) => {
                    let kind = match self.slots.get(&name) {
                        Some(slot) => slot.kind,
                        None => return Err(not_ours(&name)),
                    };
                    let merged = (kind.rebase)(was, wanted, now).map_err(|problems| {
                        StoreError::Invalid(format!(
                            "the change to {name} can't be combined with what's in the file now: {}",
                            first_problem(&problems)
                        ))
                    })?;
                    Some(merged)
                }
                (Some(_), Some(_), None) if why == Carry::Edit => return Err(clash("deleted")),
                (None, Some(_), Some(_)) if why == Carry::Edit => return Err(clash("added")),
                // It has come back by hand since, and stays.
                (None, Some(_), Some(_)) | (_, None, None) => continue,
                (_, Some(wanted), None) => Some(wanted.clone()),
                // Whatever was edited: the file is backed up.
                (_, None, Some(_)) => None,
            };
            files.put(&name, value);
            scope.insert(name);
        }
        Ok((files, scope))
    }
}
