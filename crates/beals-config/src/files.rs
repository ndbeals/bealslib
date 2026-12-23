//! Loading and saving real files without overwriting what someone else changed.

use std::io;
use std::path::Path;

use beals_files::{Fs, Replaced};

use crate::file::rebase_text;
use crate::{ConfigFile, Diagnostic, KeyPath, MergeNote, Mode, Parsed, PatchError, Severity};

/// How many times [`save`] tries before it gives up with [`SaveError::Busy`].
const ATTEMPTS: usize = 3;

/// A file as it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded<T> {
    pub read: Result<Parsed<T>, Vec<Diagnostic>>,
    /// The exact bytes read, to pass to [`save`] as `seen`. `None`: there's no file, and it reads
    /// as an empty file (see [`load`]).
    pub bytes: Option<Vec<u8>>,
}

/// A saved file.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedFile<T> {
    /// What the file holds now: the draft, with any hand edits made since it was loaded.
    pub value: T,
    /// The bytes the file holds now, to pass to the next [`save`] as `seen`.
    pub bytes: Vec<u8>,
    /// Where a hand edit and the draft met (see [`rebase`](crate::rebase)). Empty when nothing changed meanwhile.
    pub notes: Vec<MergeNote>,
    /// In lenient mode, what was left as it was (see [`crate::Saved::untouched`]).
    pub untouched: Vec<KeyPath>,
}

/// Why [`save`] failed. Nothing here holds the file's text.
#[derive(Debug)]
pub enum SaveError {
    Io(io::Error),
    Patch(PatchError),
    /// The file was changed by hand in a way that can't be merged with the draft.
    Unmergeable,
    /// The file was still changing after [`ATTEMPTS`] attempts.
    Busy,
    /// It's a `.pkl` file, which only people edit.
    ReadOnly,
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

/// Writes `draft` to `path`, keeping everything else in the file. `base` is the value that was
/// loaded and `seen` its bytes ([`Loaded::bytes`]). If the file changed since, the draft's changes
/// are merged into what's there now and the save is tried again, up to three times. A file that
/// was deleted meanwhile is recreated with the draft.
///
/// A save that would write the bytes the file already has leaves it alone: no write and no new
/// modification time. That includes `private`: the permissions of a file that exists are not
/// re-applied then.
///
/// The file's folder must exist; `save` doesn't create it (the app makes it, with the owner and
/// permissions it needs, through [`Fs::create_dir`]).
///
/// # Errors
///
/// [`SaveError`]: the file can't be read or written, the draft can't be patched into it, the
/// changes can't be merged, the file kept changing, or it's a `.pkl` file.
pub fn save<T: ConfigFile>(
    fs: &impl Fs,
    path: &Path,
    base: &T,
    draft: &T,
    seen: Option<&[u8]>,
    mode: &Mode,
    private: bool,
) -> Result<SavedFile<T>, SaveError> {
    if is_pkl(path) {
        return Err(SaveError::ReadOnly);
    }
    let mut expected = seen.map(<[u8]>::to_vec);
    let (mut value, mut notes) = (draft.clone(), Vec::new());
    for attempt in 1..=ATTEMPTS {
        if let Some(file) = save_over(fs, path, &value, expected.as_deref(), mode, private)? {
            return Ok(SavedFile { notes, ..file });
        }
        if attempt == ATTEMPTS {
            break;
        }
        expected = fs.read(path)?;
        (value, notes) = match &expected {
            // Deleted since: nothing to merge with.
            None => (draft.clone(), Vec::new()),
            Some(bytes) => {
                let text = text_of(bytes).map_err(unreadable)?;
                let rebased = rebase_text(base, draft, text, mode).map_err(unreadable)?;
                rebased.ok_or(SaveError::Unmergeable)?
            }
        };
    }
    Err(SaveError::Busy)
}

/// One attempt of [`save`], for a caller that merges by itself: writes `value` to `path` as it is, if the file still
/// has the bytes `seen`. `None` if it has others: nothing is written then.
///
/// # Errors
///
/// As [`save`], but never [`SaveError::Unmergeable`] or [`SaveError::Busy`].
pub fn save_over<T: ConfigFile>(
    fs: &impl Fs,
    path: &Path,
    value: &T,
    seen: Option<&[u8]>,
    mode: &Mode,
    private: bool,
) -> Result<Option<SavedFile<T>>, SaveError> {
    if is_pkl(path) {
        return Err(SaveError::ReadOnly);
    }
    let (bytes, untouched) = render(value, seen, mode)?;
    // Nothing to write: check the file is still what was expected, and if so, don't touch it.
    let is_saved = if seen == Some(&bytes[..]) {
        fs.read(path)?.as_deref() == seen
    } else {
        fs.replace(path, seen, Some(&bytes), private)? == Replaced::Done
    };
    Ok(is_saved.then(|| SavedFile {
        value: value.clone(),
        bytes,
        notes: Vec::new(),
        untouched,
    }))
}

fn is_pkl(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pkl"))
}

/// The bytes that make `current` hold `value`: `current` itself if it already does.
fn render<T: ConfigFile>(
    value: &T,
    current: Option<&[u8]>,
    mode: &Mode,
) -> Result<(Vec<u8>, Vec<KeyPath>), SaveError> {
    let text = match current {
        Some(bytes) => text_of(bytes).map_err(unreadable)?,
        None => "",
    };
    // `patch_with` gives an unchanged file back byte for byte.
    let saved = value.patch_with(text, mode).map_err(SaveError::Patch)?;
    Ok((saved.text.into_bytes(), saved.untouched))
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
