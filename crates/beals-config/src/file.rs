//! Whole files. They work on text in memory only; reading and writing real files is the app's job.

use crate::patch::{patch_around, restore_endings};
use crate::{
    Diagnostic, Field, FileType, KeyPath, Labels, Layout, Node, NodeKind, Presence, ReadCx, Seg,
    Severity, Shape, TableShape, Value, normalize,
};

/// What [`ConfigFile::patch_with`] gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub text: String,
    /// In lenient mode, the parts of the new text that couldn't be read and were left as they
    /// were: each item kept raw or left out, and each bad value that's read as its default.
    /// What went with a table or item that was removed isn't listed.
    pub untouched: Vec<KeyPath>,
}

/// A file's value, and the problems it had, which are all warnings.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed<T> {
    pub value: T,
    pub problems: Vec<Diagnostic>,
}

/// How [`ConfigFile::read_with`] treats a problem.
#[derive(Clone, Copy, Default)]
pub enum Mode<'a> {
    /// Any error fails the read.
    #[default]
    Strict,
    /// Reads what it can. A bad field with a default takes its default, a bad item of a `Vec` is
    /// dropped and a bad [`Entry`] is kept as [`Entry::Raw`]. Their errors become warnings. Text
    /// that isn't TOML, a bad `version`, and an error with nothing to fall back on (such as a
    /// missing required or optional key's bad value) still fail the read, or the table holding it.
    ///
    /// `on_problem` sees each warning, after [`ConfigFile::clean_diagnostics`], and can make it
    /// an error again, which fails the read. Its message stays as it is.
    Lenient {
        on_problem: Option<&'a (dyn Fn(&Diagnostic) -> OnProblem + Sync)>,
    },
}

/// What a lenient read does with a problem.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OnProblem {
    /// Keep the warning, and the default the value fell back to.
    UseDefault,
    /// Make it an error, so the read fails.
    Fail,
}

/// A list item that's kept even when it can't be read: in lenient mode, as [`Raw`], so an app can
/// show it and pass it back unchanged. In strict mode, an item that can't be read is an error.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry<T> {
    Read(T),
    Raw(Raw),
}

/// A list item that couldn't be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    /// What the file has, which is what [`FileType::to_value`] gives, so a patch leaves it alone.
    pub value: Value,
    /// The item's exact text, with LF line endings: an inline item's own text, or a `[[table]]`
    /// from its header to the end of the line of its last value.
    pub text: String,
}

impl<C, T: FileType<C>> FileType<C> for Entry<T> {
    const ID_KEY: Option<&'static str> = T::ID_KEY;
    const KIND_KEY: Option<&'static str> = T::KIND_KEY;

    fn shape() -> Shape {
        T::shape()
    }

    fn to_value(&self) -> Value {
        match self {
            Entry::Read(value) => value.to_value(),
            Entry::Raw(raw) => raw.value.clone(),
        }
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        if !cx.is_lenient() {
            return T::from_node(node, cx).map(Entry::Read);
        }
        let value = cx.leniently(|cx| T::from_node(node, cx));
        Some(value.map_or_else(
            || {
                Entry::Raw(Raw {
                    value: node.to_value(),
                    text: raw_text(cx.text(), node),
                })
            },
            Entry::Read,
        ))
    }
}

#[cfg(feature = "json-schema")]
impl<T: schemars::JsonSchema> schemars::JsonSchema for Entry<T> {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        T::schema_name()
    }

    fn schema_id() -> std::borrow::Cow<'static, str> {
        T::schema_id()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        T::json_schema(generator)
    }
}

/// The text of an item, as [`Raw::text`] says, in `text`, the normalised text it was read from.
fn raw_text(text: &str, node: &Node) -> String {
    let mut end = last_end(node);
    // A `[[table]]`'s own span is only its header.
    let has_header = text
        .get(node.span.clone())
        .is_some_and(|t| t.starts_with('['));
    if has_header && matches!(node.kind, NodeKind::Table(_)) {
        end = text
            .get(end..)
            .and_then(|rest| rest.find('\n'))
            .map_or(text.len(), |i| end + i);
    }
    let text = text.get(node.span.start..end);
    text.unwrap_or_default().to_owned()
}

/// Where the last key or value in `node` ends.
fn last_end(node: &Node) -> usize {
    let inner = match &node.kind {
        NodeKind::List(items) => items.iter().map(last_end).max(),
        NodeKind::Table(entries) => entries
            .iter()
            .map(|(key, value)| key.span.end.max(last_end(value)))
            .max(),
        _ => None,
    };
    inner.unwrap_or(0).max(node.span.end)
}

/// Why a file couldn't be patched. `Debug` never includes any of the file's text.
#[derive(Clone, Debug, PartialEq)]
pub enum PatchError {
    /// The file has errors, so it's left alone.
    Unreadable(Vec<Diagnostic>),
    /// The file's layout can't be kept. If `toml_edit` can't write it back unchanged, this is the
    /// first line that differs. Otherwise, it's where the part that can't be edited safely is.
    Layout { line: u32 },
    /// Patching didn't give the config that was asked for.
    Mismatch,
}

/// The message of the error from [`ConfigFile::check`] when nothing more specific is known.
const NOT_SAVABLE: &str = "this config can't be saved as it is: reading it back from a file \
                           gives something different";

/// A whole file.
///
/// A type from another crate can't be one: `ConfigFile`, `load`, `OpenFile` and `patch` have no marker.
/// Put it in a struct of your own as its only field, with `#[file(flatten)]`.
#[diagnostic::on_unimplemented(
    note = "if {Self} is from another crate, put it in a local struct as its only field, with `#[file(flatten)]`, and implement `ConfigFile` for that"
)]
pub trait ConfigFile: FileType + Clone + PartialEq {
    /// The `version` it's written with, and the newest one this program can read. With one, the
    /// file must start with `version`, which is checked before anything else, and isn't part of
    /// [`FileType::shape`] or [`FileType::to_value`]. `None` for a file without one.
    const VERSION: Option<i64> = None;

    /// What the error about a file from a newer version calls this program, such as `"MyApp"`.
    const PROGRAM: &'static str = "the program";

    /// Reads `text` (normalised first). `Err` has every diagnostic, errors and warnings, if
    /// there's any error.
    ///
    /// # Errors
    ///
    /// Every diagnostic, if `text` isn't valid TOML or has any error as this type.
    fn read(text: &str) -> Result<Parsed<Self>, Vec<Diagnostic>> {
        Self::read_with(text, &Mode::Strict)
    }

    /// Like [`ConfigFile::read`], in either [`Mode`].
    ///
    /// # Errors
    ///
    /// Every diagnostic, if `text` has any error in `mode`.
    fn read_with(text: &str, mode: &Mode) -> Result<Parsed<Self>, Vec<Diagnostic>> {
        read_text(text, mode).map(|(parsed, _)| parsed)
    }

    /// Changes `text` (normalised first) to hold `self`, and nothing else in it. `""` makes a new
    /// file. If `text` already holds `self`, this gives it back byte for byte. Otherwise its line
    /// endings are as [`patch`](crate::patch) says.
    ///
    /// The result is always read back, so it's an error if it wouldn't load as `self` (except for
    /// what [`ConfigFile::as_loaded`] leaves out).
    ///
    /// # Errors
    ///
    /// A [`PatchError`] if `text` has errors, its layout can't be kept, or the result wouldn't load
    /// as `self`.
    fn patch(&self, text: &str) -> Result<String, PatchError> {
        self.patch_with(text, &Mode::Strict).map(|saved| saved.text)
    }

    /// Like [`ConfigFile::patch`], in either [`Mode`]. Strict mode refuses a file with any error.
    /// Lenient mode patches from what a lenient read of `text` gives, with each raw item as its
    /// [`Raw::value`], so the parts that can't be read are left as they are. Its result must read
    /// back (leniently) as `self`, with no problem that `text` didn't have.
    ///
    /// Removing a table or list item removes the parts in it that can't be read too. In a list
    /// without an `id_key`, deleting one item and changing another in one save can leave the first
    /// one's unreadable field on the second.
    ///
    /// # Errors
    ///
    /// The same as [`ConfigFile::patch`].
    fn patch_with(&self, text: &str, mode: &Mode) -> Result<Saved, PatchError> {
        let original = text;
        let text = normalize(text);
        let new = self.as_loaded();
        let (old_value, new_value, old_problems, opaque) = if text.is_empty() {
            let new = with_version::<Self>(self.to_value());
            (Value::Table(Vec::new()), new, Vec::new(), Vec::new())
        } else {
            let (old, opaque) = read_text::<Self>(&text, mode).map_err(PatchError::Unreadable)?;
            if old.value == new {
                let text = original.to_owned();
                return Ok(Saved {
                    text,
                    untouched: opaque,
                });
            }
            let file = Node::parse(&text).map_err(|_| PatchError::Mismatch)?;
            let (old_value, new_value) = self.values_to_patch(&old.value, &file)?;
            let old_value = with_version::<Self>(old_value);
            (
                old_value,
                with_version::<Self>(new_value),
                old.problems,
                opaque,
            )
        };
        let shape = file_shape::<Self>();
        let patched = patch_around(&text, &old_value, &new_value, &shape, &opaque, None)?;
        match read_text::<Self>(&patched, mode) {
            Ok((read, untouched))
                if read.value == new
                    && (matches!(mode, Mode::Strict)
                        || has_no_new_problems(&read.problems, &old_problems)) =>
            {
                Ok(Saved {
                    text: restore_endings(original, patched),
                    untouched,
                })
            }
            _ => Err(PatchError::Mismatch),
        }
    }

    /// What [`ConfigFile::patch`] changes from and to. `old` is what's in `file`. Each list in the
    /// first value must have an item for each one in the file, in the same order.
    ///
    /// # Errors
    ///
    /// A [`PatchError`] if the values can't be made. The default never fails.
    fn values_to_patch(&self, old: &Self, file: &Node) -> Result<(Value, Value), PatchError> {
        let _ = file;
        Ok((old.to_value(), self.to_value()))
    }

    /// Whether `self` can be written and read back as it is, with exactly the rules used for
    /// loading. Positions mean nothing here, so only the paths and messages do.
    ///
    /// # Errors
    ///
    /// Every diagnostic, if reading `self` back would fail or give something different.
    fn check(&self) -> Result<(), Vec<Diagnostic>> {
        let node = Node::from_value(&self.to_value());
        let mut cx = ReadCx::new();
        let value = Self::from_node(&node, &mut cx);
        let mut diagnostics = Self::clean_diagnostics(cx.into_diagnostics(""), false);
        let has_error = diagnostics.iter().any(|d| d.severity == Severity::Error);
        if value.as_ref() == Some(&self.as_loaded()) && !has_error {
            return Ok(());
        }
        if !has_error {
            diagnostics.push(Diagnostic {
                severity: Severity::Error,
                line: 1,
                column: 1,
                path: KeyPath::default(),
                message: NOT_SAVABLE.to_owned(),
            });
        }
        Err(diagnostics)
    }

    /// What reading this config's file gives back, when that isn't `self` itself. Only what the
    /// loader treats as the same as missing differs: see each file's docs.
    #[must_use]
    fn as_loaded(&self) -> Self {
        self.clone()
    }

    /// Every diagnostic of this file's goes through here before anyone sees it. `broken_toml` is
    /// for the one that says the text isn't TOML. It's for a file that mustn't show what's in it.
    #[must_use]
    fn clean_diagnostics(diagnostics: Vec<Diagnostic>, broken_toml: bool) -> Vec<Diagnostic> {
        let _ = broken_toml;
        diagnostics
    }
}

/// [`ConfigFile::read_with`], and where a lenient read fell back (see [`Saved::untouched`]).
fn read_text<T: ConfigFile>(
    text: &str,
    mode: &Mode,
) -> Result<(Parsed<T>, Vec<KeyPath>), Vec<Diagnostic>> {
    let text = normalize(text);
    let node = match Node::parse(&text) {
        Ok(node) => node,
        Err(diagnostics) => return Err(T::clean_diagnostics(diagnostics, true)),
    };
    read_node(&node, &text, mode)
}

/// [`read_text`] for the file `node`, whose spans are in `text`.
pub(crate) fn read_node<T: ConfigFile>(
    node: &Node,
    text: &str,
    mode: &Mode,
) -> Result<(Parsed<T>, Vec<KeyPath>), Vec<Diagnostic>> {
    let mut cx = match mode {
        Mode::Strict => ReadCx::new(),
        Mode::Lenient { .. } => ReadCx::lenient(text),
    };
    let value = read_file::<T>(node, &mut cx);
    let fallbacks = cx.fallbacks().to_vec();
    let mut diagnostics = T::clean_diagnostics(cx.into_diagnostics(text), false);
    if let Mode::Lenient {
        on_problem: Some(on_problem),
    } = mode
    {
        for diagnostic in &mut diagnostics {
            if diagnostic.severity == Severity::Warning && on_problem(diagnostic) == OnProblem::Fail
            {
                diagnostic.severity = Severity::Error;
            }
        }
    }
    let has_error = diagnostics.iter().any(|d| d.severity == Severity::Error);
    match value {
        Some(value) if !has_error => {
            let parsed = Parsed {
                value,
                problems: diagnostics,
            };
            Ok((parsed, fallbacks))
        }
        _ => {
            if !has_error {
                diagnostics.push(unexpected());
            }
            Err(diagnostics)
        }
    }
}

/// For [`OpenFile::save`](crate::OpenFile::save): [`rebase`](crate::rebase) by `rules` onto `current`, which the file
/// `text` reads as in `mode`. The error is what's wrong with the result, if that isn't a valid config. In lenient
/// mode, when it can't be read back (it holds raw items), the merged value is patched into `text` and read back from
/// there, so raw items keep their text; it must read back as merged, with no problem that `text` didn't have.
#[cfg(feature = "files")]
pub(crate) fn rebase_text<T: ConfigFile>(
    base: &T,
    draft: &T,
    current: &Parsed<T>,
    text: &str,
    mode: &Mode,
    rules: &crate::MergeRules,
) -> Result<(T, Vec<crate::MergeNote>), Vec<Diagnostic>> {
    let (base, draft) = (base.to_value(), draft.to_value());
    let old = current.value.to_value();
    let merged = crate::merge(&base, &draft, &old, &T::shape(), rules);
    let diagnostics = match crate::merge::read_back(&merged.value) {
        Ok(value) => return Ok((value, merged.notes)),
        Err(diagnostics) => T::clean_diagnostics(diagnostics, false),
    };
    // Only a lenient read's raw items need the text: `read_back` is strict.
    let read = match mode {
        Mode::Strict => None,
        Mode::Lenient { .. } => patch_and_read(&merged.value, current, text, mode),
    };
    read.map(|value| (value, merged.notes)).ok_or(diagnostics)
}

/// The lenient part of [`rebase_text`].
#[cfg(feature = "files")]
fn patch_and_read<T: ConfigFile>(
    merged: &Value,
    current: &Parsed<T>,
    text: &str,
    mode: &Mode,
) -> Option<T> {
    let text = normalize(text);
    let file = Node::parse(&text).ok()?;
    let (_, opaque) = read_node::<T>(&file, &text, mode).ok()?;
    // As the type says to patch it. A value that isn't read as it was merged fails the check below.
    let value = T::from_node(&Node::from_value(merged), &mut ReadCx::lenient(""))?;
    let (old, new) = value.values_to_patch(&current.value, &file).ok()?;
    let (old, new) = (with_version::<T>(old), with_version::<T>(new));
    let patched = patch_around(&text, &old, &new, &file_shape::<T>(), &opaque, None).ok()?;
    let (read, _) = read_text::<T>(&patched, mode).ok()?;
    let is_merged =
        read.value.to_value() == *merged && has_no_new_problems(&read.problems, &current.problems);
    is_merged.then_some(read.value)
}

/// Whether each of `new`'s problems is one of `old`'s, by path and message, counting each old one
/// once. Indexes in paths don't count, since a list's items move when one before them is deleted.
// Two things pass, on purpose. A raw item replaced by a copy of another one with the same problem:
// the app asked for that, since the caller also checks that the result reads back as its value.
// And an unreadable field left on another item, as `ConfigFile::patch_with` says: an `id_key`
// prevents that, and rewriting the item instead would lose the field on ordinary edits.
fn has_no_new_problems(new: &[Diagnostic], old: &[Diagnostic]) -> bool {
    let key = |diagnostic: &Diagnostic| {
        let keys = diagnostic
            .path
            .0
            .iter()
            .filter(|seg| matches!(seg, Seg::Key(_)));
        (
            keys.cloned().collect::<Vec<_>>(),
            diagnostic.message.clone(),
        )
    };
    let mut old: Vec<_> = old.iter().map(key).collect();
    new.iter().all(|problem| {
        let problem = key(problem);
        let found = old.iter().position(|old| *old == problem);
        found.map(|index| old.swap_remove(index)).is_some()
    })
}

/// Reads a whole file: its `version` first, if it has one, then the rest with `T`'s reader.
fn read_file<T: ConfigFile>(node: &Node, cx: &mut ReadCx) -> Option<T> {
    let Some(supported) = T::VERSION else {
        return T::from_node(node, cx);
    };
    read_version(node, cx, supported, T::PROGRAM)?;
    let mut rest = node.clone();
    if let NodeKind::Table(entries) = &mut rest.kind {
        entries.retain(|(key, _)| key.name != "version");
    }
    T::from_node(&rest, cx)
}

/// A whole file's value: `value`, with `version` first if it has one.
fn with_version<T: ConfigFile>(mut value: Value) -> Value {
    if let (Some(version), Value::Table(entries)) = (T::VERSION, &mut value) {
        entries.insert(0, version_entry(version));
    }
    value
}

/// A whole file's shape: `T`'s, with `version` first if it has one.
pub(crate) fn file_shape<T: ConfigFile>() -> Shape {
    let mut shape = T::shape();
    let Some(version) = T::VERSION else {
        return shape;
    };
    while let Shape::Named(_, named) = shape {
        shape = named();
    }
    match &mut shape {
        Shape::Table(TableShape { fields, .. }) => fields.insert(0, version_field(version)),
        Shape::Tagged { variants, .. } => {
            for (_, TableShape { fields, .. }) in variants {
                fields.insert(0, version_field(version));
            }
        }
        _ => {}
    }
    shape
}

fn unexpected() -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        line: 1,
        column: 1,
        path: KeyPath::default(),
        message: "the file couldn't be read".to_owned(),
    }
}

/// The `version` field of a whole file's shape.
fn version_field(version: i64) -> Field {
    Field {
        name: "version",
        doc: "The version of this file's format, which only changes when older files need \
              converting. It's always the first line."
            .to_owned(),
        shape: Shape::Int(1..=version),
        presence: Presence::Required,
        labels: Labels::default(),
        layout: Layout::Auto,
    }
}

/// Checks `version` of a whole file, before anything else in it. Only this problem is reported
/// if there is one. The file's own number is never repeated.
fn read_version(node: &Node, cx: &mut ReadCx, supported: i64, program: &str) -> Option<()> {
    let NodeKind::Table(entries) = &node.kind else {
        cx.wrong_type(node, "a table");
        return None;
    };
    let version = entries.iter().find(|(key, _)| key.name == "version");
    let Some((_, version)) = version else {
        let message = format!("missing `version`: add `version = {supported}`");
        cx.within(Seg::Key("version".into()), |cx| {
            cx.error(&node.span, message);
        });
        return None;
    };
    cx.within(Seg::Key("version".into()), |cx| match version.kind {
        NodeKind::Int(found) if found < 1 => {
            cx.error(&version.span, "`version` must be 1 or more");
            None
        }
        NodeKind::Int(found) if found > supported => {
            let message = format!(
                "this file is from a newer version of {program}: this one supports \
                 `version` up to {supported}"
            );
            cx.error(&version.span, message);
            None
        }
        NodeKind::Int(_) => Some(()),
        _ => {
            cx.wrong_type(version, "a whole number");
            None
        }
    })
}

/// A whole file's `version` entry, which is written first.
fn version_entry(version: i64) -> (String, Value) {
    ("version".to_owned(), Value::Int(version))
}
