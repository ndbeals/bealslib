//! Writing one change that can span several files.
//!
//! All the new text is made and checked before anything is written. Then every file that is there is backed up, and the
//! files are written one by one, each only if it still holds the bytes it was last read with. If a write fails, or a file
//! turns out to have changed, the files already written are put back, each only if it still holds exactly what was
//! written. The store's own state changes when every file is written, and not before.
//!
//! A program that is killed between two writes leaves the files it had written changed and the rest as they were. So the
//! order matters: see [`Order`].

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use beals_config::{PatchError, Value};
use beals_files::{Fs, Replaced};
use tracing::warn;

use crate::files::{Files, first_problem};
use crate::store::{MAX_FILE, RETRIES, RETRY_WAIT, Store, StoreError};
use crate::tracked::Read;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    /// The folders' files, then the named ones as in the rules: a new profile is there before the settings name it.
    Forward,
    /// The other way round, for an undo.
    Reverse,
}

/// Why a write didn't happen.
pub(crate) enum Failure {
    /// A file isn't what it was last read as: a hand edit came first. What was written is put back.
    Changed,
    Error(StoreError),
}

/// One file's write.
pub(crate) struct Write {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    /// The bytes the file has now (`None`: it doesn't exist), which the write is conditional on.
    pub(crate) expected: Option<Vec<u8>>,
    /// The bytes to leave (`None`: delete the file).
    pub(crate) new: Option<Vec<u8>>,
    pub(crate) is_private: bool,
    /// Back up the old bytes even if the file was backed up a moment ago, because all of it goes.
    pub(crate) backs_up_always: bool,
    /// The program makes this file itself: see `Slot::made`.
    pub(crate) is_made: bool,
}

fn refused(name: &str, reason: impl Into<String>) -> StoreError {
    StoreError::Refused {
        file: name.to_owned(),
        reason: reason.into(),
    }
}

fn patch_failed(name: &str, error: PatchError) -> StoreError {
    match error {
        PatchError::Layout { line } => refused(
            name,
            format!(
                "line {line} is laid out in a way that can't be changed without rearranging the file, so the change \
                 isn't saved: edit the file by hand instead"
            ),
        ),
        PatchError::Unreadable(problems) => refused(
            name,
            format!("the file has an error: {}", first_problem(&problems)),
        ),
        PatchError::Mismatch => StoreError::Invalid(format!(
            "{name} can't be saved as asked: it would read back as something else"
        )),
    }
}

fn is_locked(error: &io::Error) -> bool {
    // Windows' sharing violation, lock violation and access denied. A read-only file also fails with
    // `PermissionDenied`, but has no code, and isn't going to change.
    matches!(error.raw_os_error(), Some(32 | 33 | 5))
}

impl<F: Fs> Store<F> {
    /// The writes that give each file in `scope` its value in `files`, in the order to make them in. A file that has
    /// it already isn't written.
    pub(crate) fn plan(
        &self,
        scope: &BTreeSet<String>,
        files: &Files,
        order: Order,
    ) -> Result<Vec<Write>, StoreError> {
        let rank = |name: &String| {
            let named = self.rules.files.iter().position(|file| file.name == *name);
            named.map_or(0, |i| i + 1)
        };
        let mut names: Vec<&String> = scope.iter().collect();
        names.sort_by_key(|name| rank(name));
        if order == Order::Reverse {
            names.reverse();
        }
        let mut writes = Vec::new();
        for name in names {
            writes.extend(self.plan_one(name, files.value(name))?);
        }
        Ok(writes)
    }

    fn plan_one(&self, name: &str, wanted: Option<&Value>) -> Result<Option<Write>, StoreError> {
        let known = self.slots.get(name);
        let current = self.files();
        if wanted == current.value(name) {
            return Ok(None);
        }
        let Some(wanted) = wanted else {
            if self.is_named(name) {
                let problem = format!("{name} can't be deleted, as it always has a value");
                return Err(StoreError::Invalid(problem));
            }
            let expected = known.and_then(|slot| slot.file.raw.clone());
            return Ok(known.filter(|_| expected.is_some()).map(|slot| Write {
                name: name.to_owned(),
                path: slot.path.clone(),
                expected,
                new: None,
                is_private: slot.is_private,
                backs_up_always: true,
                is_made: false,
            }));
        };
        let made;
        let slot = match known {
            Some(slot) => slot,
            None => {
                made = self.new_slot(name, false).ok_or_else(|| not_ours(name))?;
                &made
            }
        };
        let expected = slot.file.raw.clone();
        if expected.is_none() {
            self.can_make(name)?;
        }
        let old = slot.file.as_written().unwrap_or_default();
        let text = (slot.kind.patch)(wanted, old).map_err(|e| patch_failed(name, e))?;
        Ok((expected.is_none() || text != old).then(|| Write {
            name: name.to_owned(),
            path: slot.path.clone(),
            expected,
            new: Some(text.into_bytes()),
            is_private: slot.is_private,
            backs_up_always: false,
            is_made: false,
        }))
    }

    /// Whether a new file `name` wouldn't get in the way of one that is there.
    pub(crate) fn can_make(&self, name: &str) -> Result<(), StoreError> {
        match self.lookalike(name) {
            None => Ok(()),
            Some(other) => Err(refused(
                name,
                format!(
                    "there is a file `{other}`, which differs only in letter case: rename or remove it"
                ),
            )),
        }
    }

    /// Makes `writes`, all or none. Gives the names of the files whose value was used for the first time by that.
    /// After a [`Failure::Error`] the message says which files couldn't be put back, if any.
    pub(crate) fn execute(
        &mut self,
        writes: &[Write],
        now: SystemTime,
    ) -> Result<BTreeSet<String>, Failure> {
        let is_too_large =
            |write: &&Write| (write.new.as_ref()).is_some_and(|new| new.len() as u64 > MAX_FILE);
        if let Some(write) = writes.iter().find(is_too_large) {
            let reason = "it would be larger than 1 MiB, and then not be read any more";
            return Err(Failure::Error(refused(&write.name, reason)));
        }
        // Every backup first: if one can't be made, nothing has been changed.
        for write in writes {
            let Some(old) = write.expected.as_deref().filter(|_| !write.is_private) else {
                continue;
            };
            let force = write.backs_up_always;
            let made = self.backups.rolling(&self.fs, &write.name, old, now, force);
            made.map_err(|e| {
                let reason =
                    format!("the old file couldn't be backed up, so nothing was changed: {e}");
                save_failed(write, io::Error::new(e.kind(), reason))
            })?;
        }
        let mut done: Vec<&Write> = Vec::new();
        for write in writes {
            let error = match self.write_one(write) {
                Ok(Replaced::Done) => {
                    done.push(write);
                    continue;
                }
                Ok(Replaced::Changed) => None,
                Err(e) => Some(e),
            };
            let lost = self.put_back(&done);
            return Err(match error {
                None if lost.is_empty() => Failure::Changed,
                Some(e) if lost.is_empty() => save_failed(write, e),
                error => {
                    let error = error.unwrap_or_else(|| io::Error::other("it was edited by hand"));
                    let reason = format!(
                        "{error}; also {}, so the next look at the files takes what's there in as a hand edit",
                        lost.join(" and ")
                    );
                    save_failed(write, io::Error::new(error.kind(), reason))
                }
            });
        }
        let mut late = BTreeSet::new();
        for write in writes {
            self.record(write, &mut late);
        }
        late.extend(self.apply_named());
        Ok(late)
    }

    fn write_one(&self, write: &Write) -> io::Result<Replaced> {
        if write.expected.is_none()
            && let Some(folder) = write.path.parent()
        {
            self.fs.create_dir(folder, false)?;
        }
        let (expected, new) = (write.expected.as_deref(), write.new.as_deref());
        self.replace(write, expected, new)
    }

    /// Puts back the files in `done`, newest first. Says what couldn't be.
    fn put_back(&self, done: &[&Write]) -> Vec<String> {
        let mut lost = Vec::new();
        for write in done.iter().rev() {
            let (expected, new) = (write.expected.as_deref(), write.new.as_deref());
            match self.replace(write, new, expected) {
                Ok(Replaced::Done) => {}
                Ok(Replaced::Changed) => {
                    warn!(file = %write.name, "not put back: it was changed since it was written");
                    lost.push(format!("{} was changed by someone else", write.name));
                }
                Err(e) => {
                    warn!(file = %write.name, error = %e, "could not put back a file");
                    lost.push(format!("{} couldn't be put back ({e})", write.name));
                }
            }
        }
        lost
    }

    /// [`Fs::replace`], tried again a few times if another program has the file open.
    fn replace(
        &self,
        write: &Write,
        expected: Option<&[u8]>,
        new: Option<&[u8]>,
    ) -> io::Result<Replaced> {
        let replace = || {
            self.fs
                .replace(&write.path, expected, new, write.is_private)
        };
        let mut result = replace();
        for _ in 0..RETRIES {
            match &result {
                Err(e) if is_locked(e) => {
                    self.fs.pause(RETRY_WAIT);
                    result = replace();
                }
                _ => break,
            }
        }
        result
    }

    /// Takes in a file that was just written, so that the next look at it finds nothing new. The caller applies the
    /// named files, which go together.
    fn record(&mut self, write: &Write, late: &mut BTreeSet<String>) {
        if !self.slots.contains_key(&write.name)
            && let Some(slot) = self.new_slot(&write.name, false)
        {
            self.slots.insert(write.name.clone(), slot);
        }
        let Some(slot) = self.slots.get_mut(&write.name) else {
            return;
        };
        slot.file.observe(match &write.new {
            Some(bytes) => Read::Bytes(bytes.clone()),
            None => Read::Missing,
        });
        if write.is_made {
            slot.made.clone_from(&slot.file.text);
        }
        if slot.default.is_none() {
            slot.file.apply();
            if std::mem::take(&mut slot.is_late) {
                late.insert(write.name.clone());
            }
        }
    }
}

fn save_failed(write: &Write, source: io::Error) -> Failure {
    Failure::Error(StoreError::Save {
        file: write.name.clone(),
        source,
    })
}

pub(crate) fn not_ours(name: &str) -> StoreError {
    StoreError::Invalid(format!("{name} isn't the name of one of our files"))
}
