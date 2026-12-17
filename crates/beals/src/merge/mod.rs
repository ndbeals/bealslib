//! Merging template changes into project files. Every input is LF.

mod json;
mod text;
mod toml;

pub use json::merge_json;
pub use text::{merge_lines, merge_text};
pub use toml::merge_toml;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Conflict,
    Kept,
    Deleted,
    Removed,
    Skipped,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub kind: NoteKind,
    pub path: String,
    pub detail: String,
}

#[derive(Debug)]
pub struct Merged {
    pub content: String,
    pub notes: Vec<Note>,
    /// Every conflict the merge found, whether or not a decision settled it.
    pub conflicts: Vec<Conflict>,
}

/// What to do with one conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Keep the project's version.
    Yours,
    /// Take the template's version.
    Template,
    /// The project's lines, then the template's (text hunks only).
    Both,
    /// Keep the conflict markers (text hunks only).
    Leave,
}

/// Conflict id to choice. An id with no conflict behind it is ignored.
pub type Decisions = std::collections::BTreeMap<String, Choice>;

/// A place where the project and the template both changed what the last render had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// Stable between runs on the same inputs: `path#hunk` for text, `path#key` for TOML and JSON.
    pub id: String,
    pub path: String,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// A block of lines, each side as its text with line endings.
    Hunk {
        base: String,
        yours: String,
        template: String,
    },
    /// A key, each side as its displayed text.
    Key {
        key: String,
        base: Option<String>,
        yours: String,
        template: String,
    },
}
