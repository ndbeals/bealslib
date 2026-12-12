//! Merging template changes into project files. Every input is LF.

mod text;

pub use text::{merge_lines, merge_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Conflict,
    Kept,
    Deleted,
    Removed,
    Skipped,
}

#[derive(Debug)]
pub struct Note {
    pub kind: NoteKind,
    pub path: String,
    pub detail: String,
}

#[derive(Debug)]
pub struct Merged {
    pub content: String,
    pub notes: Vec<Note>,
}
