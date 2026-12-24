//! Loading and saving real files without overwriting what someone else changed.

use std::path::{Path, PathBuf};
use std::{fmt, io};

use beals_files::{Fs, RealFs, Replaced};

use crate::file::rebase_text;
use crate::{
    ConfigFile, Diagnostic, KeyPath, MergeNote, MergeRules, Mode, Node, Parsed, PatchError, ReadCx,
    Severity, Value, merge,
};

/// How many times a save tries before it gives up with [`SaveError::Busy`].
const ATTEMPTS: usize = 3;

/// A file as it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded<T> {
    pub read: Result<Parsed<T>, Vec<Diagnostic>>,
    /// The exact bytes read. `None`: there's no file, and it reads as an empty file (see [`load`]).
    pub bytes: Option<Vec<u8>>,
}

/// A saved file.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedFile<T> {
    /// What the file holds now: the draft, with what else changed since its base.
    pub value: T,
    /// The bytes the file holds now.
    pub bytes: Vec<u8>,
    /// Where a hand edit and the draft met (see [`merge`]). Empty when nothing else changed.
    pub notes: Vec<MergeNote>,
    /// In lenient mode, what was left as it was (see [`crate::Saved::untouched`]).
    pub untouched: Vec<KeyPath>,
}

/// Why a file couldn't be opened.
#[derive(Debug)]
pub enum OpenError {
    Io(io::Error),
    /// Every diagnostic of the file.
    Bad(Vec<Diagnostic>),
}

impl fmt::Display for OpenError {
    /// The first error with its line, and how many more there are.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let diagnostics = match self {
            OpenError::Io(error) => return write!(f, "couldn't read the file: {error}"),
            OpenError::Bad(diagnostics) => diagnostics,
        };
        let mut errors = diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.severity == Severity::Error);
        let Some(first) = errors.next() else {
            return f.write_str("the file couldn't be read");
        };
        write!(f, "line {}: {}", first.line, first.message)?;
        match errors.count() {
            0 => Ok(()),
            more => write!(f, " (and {more} more)"),
        }
    }
}

impl std::error::Error for OpenError {}

/// Why a file can't be edited.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    /// It's a `.pkl` file, which only people edit.
    Pkl,
    /// It has an item that can't be read ([`Entry::Raw`](crate::Entry::Raw)), which can't be made from a [`Value`]
    /// again. Only [`OpenFile::save_value`] refuses it.
    RawItem,
}

/// Why a save failed. Nothing here holds the file's text.
#[derive(Debug)]
pub enum SaveError {
    Io(io::Error),
    Patch(PatchError),
    /// The draft isn't a valid config. Only from [`OpenFile::save_value`].
    Invalid(Vec<Diagnostic>),
    /// The file was changed by hand in a way that can't be merged with the draft: what is wrong with the two together.
    Unmergeable(Vec<Diagnostic>),
    /// The file was still changing after three attempts.
    Busy,
    ReadOnly(ReadOnly),
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        SaveError::Io(error)
    }
}

/// Reads the file at `path`. A missing one reads as an empty file (just its `version`, if it has
/// one), so the type's own defaults apply; if it has required keys, `read` is an error.
///
/// With the feature `pkl`, a `.pkl` file is read with `read_pkl`, from the real disk whatever `fs` is.
/// A change to a file it imports doesn't change [`Loaded::bytes`].
///
/// # Errors
///
/// An I/O error from reading the file. What's wrong with its content is in [`Loaded::read`].
pub fn load<T: ConfigFile>(fs: &impl Fs, path: &Path, mode: &Mode) -> io::Result<Loaded<T>> {
    let bytes = fs.read(path)?;
    let read = match &bytes {
        None => {
            let empty =
                T::VERSION.map_or_else(String::new, |version| format!("version = {version}\n"));
            T::read_with(&empty, mode)
        }
        #[cfg(feature = "pkl")]
        Some(_) if is_pkl(path) => crate::read_pkl(path, mode),
        Some(bytes) => text_of(bytes).and_then(|text| T::read_with(text, mode)),
    };
    Ok(Loaded { read, bytes })
}

/// A settings file that is open for changes: where it is and how it is read, merged and written.
///
/// A save writes only what changed from its base to its draft, and keeps everything else in the file. It always starts
/// from the file as it is then, so what was changed by hand since stays. If the file changes during the save, all of it
/// is done again, up to three times. A file that was deleted is made again with the whole draft. A missing folder is an
/// error, unless [`OpenFile::make_folder`] is set.
///
/// The base is what the file held when the draft was made from it. That can be older than [`OpenFile::value`], which is as
/// the file was last read: with that as the base, a change back to an old value would be lost.
///
/// What the program itself changed after reading, such as a migrated value, belongs in the draft and not in the base.
/// Only what differs between the two is a change to save, so what is in both isn't written, also if the file lacks it.
///
/// A save that would write the bytes the file already has leaves it alone: no write and no new
/// modification time. That includes [`OpenFile::private`]: the permissions of a file that exists are not
/// re-applied then.
pub struct OpenFile<T, F = RealFs> {
    fs: F,
    path: PathBuf,
    mode: Mode<'static>,
    private: bool,
    makes_folder: bool,
    rules: MergeRules,
    /// The file as it was last read or saved.
    read: Parsed<T>,
    read_only: Option<ReadOnly>,
}

impl<T: ConfigFile, F: Fs> OpenFile<T, F> {
    /// Reads the file at `path`, as [`load`] does. A missing one is the type's defaults.
    ///
    /// # Errors
    ///
    /// [`OpenError`]: the file can't be read, or has errors in `mode`.
    pub fn open(fs: F, path: impl Into<PathBuf>, mode: Mode<'static>) -> Result<Self, OpenError> {
        let path = path.into();
        let read = read(&fs, &path, &mode)?;
        Ok(OpenFile {
            read_only: why_read_only(&path, &mode, &read.value),
            fs,
            path,
            mode,
            private: false,
            makes_folder: false,
            rules: MergeRules::default(),
            read,
        })
    }

    /// Only the user can read the file, and its folder if a save makes that.
    #[must_use]
    pub fn private(self) -> Self {
        OpenFile {
            private: true,
            ..self
        }
    }

    /// A save makes the file's folder if it is missing, with the folders above it. Not for a folder that the user chose:
    /// its path may be mistyped, or its drive not there.
    ///
    /// The folders belong to the user that the program runs as. For root acting for a user they are that user's only if the
    /// file system has the owner (`RealFs::with_owner`), and root's otherwise. They get the usual permissions, but with
    /// [`OpenFile::private`] only the user can open the file's own folder.
    #[must_use]
    pub fn make_folder(self) -> Self {
        OpenFile {
            makes_folder: true,
            ..self
        }
    }

    /// How a save merges what was changed by hand. [`MergeRules::default`] if not set.
    #[must_use]
    pub fn rules(self, rules: MergeRules) -> Self {
        OpenFile { rules, ..self }
    }

    /// What the file held when it was last read or saved.
    #[must_use]
    pub fn value(&self) -> &T {
        &self.read.value
    }

    /// What was wrong with the file when it was last read, also by a save that failed. All warnings.
    #[must_use]
    pub fn problems(&self) -> &[Diagnostic] {
        &self.read.problems
    }

    #[must_use]
    pub fn mode(&self) -> Mode<'static> {
        self.mode
    }

    /// Why the file couldn't be edited when it was last read.
    #[must_use]
    pub fn read_only(&self) -> Option<ReadOnly> {
        self.read_only
    }

    /// What is wrong with `draft`: [`OpenFile::save_value`] refuses it if there is anything.
    #[must_use]
    pub fn check(&self, draft: &Value) -> Vec<Diagnostic> {
        from_value::<T>(draft).err().unwrap_or_default()
    }

    /// Reads the file again.
    ///
    /// # Errors
    ///
    /// As [`OpenFile::open`]. Nothing changes then.
    pub fn reload(&mut self) -> Result<(), OpenError> {
        let read = read(&self.fs, &self.path, &self.mode)?;
        self.took(read);
        Ok(())
    }

    /// Saves what changed from `base` to `draft`, also beside items that can't be read. `base` is a value as the file held
    /// it, such as [`OpenFile::value`] was: a value that was migrated after reading is a draft.
    ///
    /// # Errors
    ///
    /// [`SaveError`]: the file can't be read or written, the draft can't be patched into it, the
    /// changes can't be merged, the file kept changing, or it's a `.pkl` file.
    pub fn save(&mut self, base: &T, draft: &T) -> Result<SavedFile<T>, SaveError> {
        let loaded = base.as_loaded();
        self.write(draft, |file, text| {
            // Nobody else changed it. A merge would lose what the file doesn't hold, such as a secret.
            if file.read.value == loaded {
                return Ok((draft.clone(), Vec::new()));
            }
            rebase_text(base, draft, &file.read, text, &file.mode, &file.rules)
                .map_err(SaveError::Unmergeable)
        })
    }

    /// As [`OpenFile::save`], for a program that has only values, such as a settings page. It refuses a file with an
    /// item that can't be read ([`ReadOnly::RawItem`]).
    ///
    /// # Errors
    ///
    /// As [`OpenFile::save`], and if `draft` isn't a valid config.
    pub fn save_value(&mut self, base: &Value, draft: &Value) -> Result<SavedFile<T>, SaveError> {
        let whole = from_value(draft).map_err(SaveError::Invalid)?;
        self.write(&whole, |file, _| {
            if let Some(reason) = file.read_only {
                return Err(SaveError::ReadOnly(reason));
            }
            let current = file.read.value.to_value();
            let merged = merge(base, draft, &current, &T::shape(), &file.rules);
            let value = from_value(&merged.value).map_err(SaveError::Unmergeable)?;
            Ok((value, merged.notes))
        })
    }

    /// Reads the file, lets `merge` put the draft on top of that (it also gets the file's text), and writes the result.
    /// If the file changes in between, all of it again.
    fn write(
        &mut self,
        draft: &T,
        merge: impl Fn(&Self, &str) -> Result<(T, Vec<MergeNote>), SaveError>,
    ) -> Result<SavedFile<T>, SaveError> {
        if is_pkl(&self.path) {
            return Err(SaveError::ReadOnly(ReadOnly::Pkl));
        }
        for _ in 0..ATTEMPTS {
            let Loaded { read, bytes } = load(&self.fs, &self.path, &self.mode)?;
            let (value, notes) = if let Some(bytes) = &bytes {
                self.took(read.map_err(unreadable)?);
                merge(self, text_of(bytes).map_err(unreadable)?)?
            } else {
                // What was wrong with it is gone too. Nobody's settings are in it, so all of the draft's go in the new one.
                self.read.problems.clear();
                self.read_only = None;
                let folder = self.path.parent().filter(|_| self.makes_folder);
                if let Some(folder) = folder.filter(|folder| !folder.as_os_str().is_empty()) {
                    self.fs.create_dir(folder, self.private)?;
                }
                (draft.clone(), Vec::new())
            };
            if let Some(file) = self.write_over(value, notes, bytes.as_deref())? {
                self.read.value = file.value.clone();
                return Ok(file);
            }
        }
        Err(SaveError::Busy)
    }

    /// Writes `value` if the file still has the bytes `seen`. `None` if it has others: nothing is written then.
    fn write_over(
        &self,
        value: T,
        notes: Vec<MergeNote>,
        seen: Option<&[u8]>,
    ) -> Result<Option<SavedFile<T>>, SaveError> {
        let text = text_of(seen.unwrap_or_default()).map_err(unreadable)?;
        // It gives an unchanged file back byte for byte.
        let saved = value
            .patch_with(text, &self.mode)
            .map_err(SaveError::Patch)?;
        let bytes = saved.text.into_bytes();
        // Nothing to write: check the file is still what was expected, and if so, don't touch it.
        let is_saved = if seen == Some(&bytes[..]) {
            self.fs.read(&self.path)?.as_deref() == seen
        } else {
            let replaced = self
                .fs
                .replace(&self.path, seen, Some(&bytes), self.private)?;
            replaced == Replaced::Done
        };
        Ok(is_saved.then_some(SavedFile {
            value,
            bytes,
            notes,
            untouched: saved.untouched,
        }))
    }

    fn took(&mut self, read: Parsed<T>) {
        self.read_only = why_read_only(&self.path, &self.mode, &read.value);
        self.read = read;
    }
}

fn read<T: ConfigFile>(fs: &impl Fs, path: &Path, mode: &Mode) -> Result<Parsed<T>, OpenError> {
    let loaded = load(fs, path, mode).map_err(OpenError::Io)?;
    loaded.read.map_err(OpenError::Bad)
}

fn why_read_only<T: ConfigFile>(path: &Path, mode: &Mode, value: &T) -> Option<ReadOnly> {
    if is_pkl(path) {
        return Some(ReadOnly::Pkl);
    }
    let is_raw = matches!(mode, Mode::Lenient { .. }) && value.check().is_err();
    is_raw.then_some(ReadOnly::RawItem)
}

fn is_pkl(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pkl"))
}

/// `value` as a `T`, or the errors in it.
fn from_value<T: ConfigFile>(value: &Value) -> Result<T, Vec<Diagnostic>> {
    let mut cx = ReadCx::new();
    let read = T::from_node(&Node::from_value(value), &mut cx);
    let mut errors = T::clean_diagnostics(cx.into_diagnostics(""), false);
    errors.retain(|diagnostic| diagnostic.severity == Severity::Error);
    read.filter(|_| errors.is_empty()).ok_or(errors)
}

fn unreadable(diagnostics: Vec<Diagnostic>) -> SaveError {
    SaveError::Patch(PatchError::Unreadable(diagnostics))
}

fn text_of(bytes: &[u8]) -> Result<&str, Vec<Diagnostic>> {
    std::str::from_utf8(bytes).map_err(|_| {
        vec![Diagnostic {
            severity: Severity::Error,
            line: 1,
            column: 1,
            path: KeyPath::default(),
            message: "the file isn't UTF-8 text".to_owned(),
        }]
    })
}
