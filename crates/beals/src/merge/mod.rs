//! Merging template changes into project files. Every input is LF.

mod json;
mod text;
mod toml;

use std::path::Path;

use beals_config::keep_endings;

pub use json::merge_json;
pub use text::{merge_lines, merge_text};
pub(crate) use toml::comments_lost;
pub use toml::merge_toml;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Conflict,
    Kept,
    Deleted,
    Removed,
    Skipped,
    /// A template that the project got because others need it.
    Added,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub kind: NoteKind,
    /// The file, or the template for [`NoteKind::Added`].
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

/// How a file is merged.
#[derive(PartialEq)]
pub(crate) enum Kind {
    Toml,
    Json,
    Lines,
    Owned,
}

impl Kind {
    pub(crate) fn of(path: &str) -> Kind {
        let name = path.rsplit('/').next().unwrap_or(path);
        if Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
        {
            Kind::Toml
        } else if Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            Kind::Json
        } else if name == ".gitignore" || name == ".gitattributes" {
            Kind::Lines
        } else {
            Kind::Owned
        }
    }
}

const BOM: char = '\u{feff}';

/// A project file as merged: LF, no BOM, with what it takes to write it back the same way.
pub(crate) struct Text {
    pub(crate) body: String,
    original: String,
}

impl Text {
    pub(crate) fn decode(bytes: Vec<u8>) -> Option<Text> {
        let original = String::from_utf8(bytes).ok()?;
        let text = original.strip_prefix(BOM).unwrap_or(&original);
        Some(Text {
            body: text.replace("\r\n", "\n"),
            original,
        })
    }

    /// Lines the merge kept (by a line diff) keep their own ending; new or changed
    /// lines take the dominant one.
    pub(crate) fn encode(&self, body: &str) -> String {
        let bom = if self.original.starts_with(BOM) {
            "\u{feff}"
        } else {
            ""
        };
        keep_endings(&self.original, format!("{bom}{body}"))
    }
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
