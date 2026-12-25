//! What the files hold, and what the store does with one kind of file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use beals_config::{
    ConfigFile, Diagnostic, MergeRules, Mode, Node, Parsed, PatchError, ReadCx, Severity, Value,
    merge,
};

/// The value of every file, by the file's name: `settings.toml`, `profiles/main.toml`.
///
/// It holds what the files' text reads as, so it never says how a file is laid out. A [`NamedFile`](crate::NamedFile)
/// is always in it, with its defaults if there's no file. A file of a [`FileFolder`](crate::FileFolder) is in it if
/// there is one that could be read at some time.
#[derive(Clone, Default, PartialEq)]
pub struct Files(BTreeMap<String, Value>);

/// Only the names: the files can hold secrets.
impl fmt::Debug for Files {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

impl Files {
    /// The value of the file `name`, or `None` if it isn't there.
    ///
    /// # Panics
    ///
    /// If the file is of another type than `T`: the [`Rules`](crate::Rules) say which it is.
    #[must_use]
    pub fn get<T: ConfigFile>(&self, name: &str) -> Option<T> {
        let (value, _) = from_value(self.0.get(name)?);
        Some(value.unwrap_or_else(|| panic!("`{name}` isn't a `{}`", std::any::type_name::<T>())))
    }

    /// Gives the file `name` a value. In an edit, a name that isn't there yet makes the file.
    ///
    /// # Errors
    ///
    /// What is wrong with `value`, if a file couldn't hold it: the first problem. It never shows a value, and is made to
    /// be returned from an edit's change.
    pub fn set<T: ConfigFile>(&mut self, name: &str, value: &T) -> Result<(), String> {
        let new = value.as_loaded().to_value();
        // What came from a file stays allowed, whatever is wrong with it.
        if self.0.get(name) != Some(&new) {
            value
                .check()
                .map_err(|problems| format!("{name}: {}", first_problem(&problems)))?;
            self.0.insert(name.to_owned(), new);
        }
        Ok(())
    }

    /// Takes the file away. In an edit, that deletes it. Says whether it was there.
    pub fn remove(&mut self, name: &str) -> bool {
        self.0.remove(name).is_some()
    }

    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// Every file's name, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// The files of a folder, sorted: each one's name without the folder and `.toml`, and its value.
    ///
    /// # Panics
    ///
    /// As [`Files::get`].
    pub fn in_folder<T: ConfigFile>(&self, folder: &str) -> impl Iterator<Item = (&str, T)> {
        self.0.keys().filter_map(move |name| {
            let stem = name.strip_prefix(folder)?.strip_prefix('/')?;
            Some((stem.strip_suffix(".toml")?, self.get(name)?))
        })
    }

    /// The names of the files that aren't the same in `other`, or are only in one of the two.
    #[must_use]
    pub fn changed(&self, other: &Files) -> BTreeSet<String> {
        let names = self.0.keys().chain(other.0.keys());
        names
            .filter(|name| self.0.get(*name) != other.0.get(*name))
            .cloned()
            .collect()
    }

    pub(crate) fn value(&self, name: &str) -> Option<&Value> {
        self.0.get(name)
    }

    /// `None` takes the file away.
    pub(crate) fn put(&mut self, name: &str, value: Option<Value>) {
        match value {
            Some(value) => self.0.insert(name.to_owned(), value),
            None => self.0.remove(name),
        };
    }
}

/// What the store does with a file, for the type that the file is.
#[derive(Clone, Copy)]
pub(crate) struct Kind {
    pub(crate) read: fn(&str) -> Result<Parsed<Value>, Vec<Diagnostic>>,
    /// The text with the value in it, checked by reading it back.
    pub(crate) patch: fn(&Value, &str) -> Result<String, PatchError>,
    /// What changed from the first value to the second, on top of the third.
    pub(crate) rebase: fn(&Value, &Value, &Value) -> Result<Value, Vec<Diagnostic>>,
}

impl Kind {
    pub(crate) fn of<T: ConfigFile>() -> Kind {
        Kind {
            read: |text| {
                T::read_with(text, &Mode::Strict).map(|read| Parsed {
                    value: read.value.to_value(),
                    problems: read.problems,
                })
            },
            patch: |value, text| {
                let (value, _) = from_value::<T>(value);
                value.ok_or(PatchError::Mismatch)?.patch(text)
            },
            rebase: |base, draft, current| {
                let rules = MergeRules::default();
                let merged = merge(base, draft, current, &T::shape(), &rules);
                // Any warning is a failure too: the only ones that can come from a value, and not from a file, are where
                // the reader changed something to make it load.
                let (value, problems) = from_value::<T>(&merged.value);
                let value = value.filter(|_| problems.is_empty()).ok_or(problems)?;
                value.check()?;
                Ok(value.as_loaded().to_value())
            },
        }
    }
}

/// The value of an empty file of this type (with its `version`, if it has one).
pub(crate) fn empty<T: ConfigFile>() -> Result<Value, Vec<Diagnostic>> {
    let text = T::VERSION.map_or_else(String::new, |version| format!("version = {version}\n"));
    T::read(&text).map(|read| read.value.to_value())
}

/// `value` as a `T`, and what the reader says about it.
fn from_value<T: ConfigFile>(value: &Value) -> (Option<T>, Vec<Diagnostic>) {
    let mut cx = ReadCx::new();
    let read = T::from_node(&Node::from_value(value), &mut cx);
    let problems = T::clean_diagnostics(cx.into_diagnostics(""), false);
    let has_error = problems.iter().any(|p| p.severity == Severity::Error);
    (read.filter(|_| !has_error), problems)
}

/// The first error (or else the first warning) with its path. Neither shows a value.
pub(crate) fn first_problem(diagnostics: &[Diagnostic]) -> String {
    let error = diagnostics.iter().find(|d| d.severity == Severity::Error);
    match error.or(diagnostics.first()) {
        Some(d) if d.path.0.is_empty() => d.message.clone(),
        Some(d) => format!("{}: {}", d.path, d.message),
        None => "it isn't valid".to_owned(),
    }
}
