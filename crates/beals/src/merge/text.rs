//! Line merge and whole-file merge.

use std::collections::HashSet;

use anyhow::{Context, Result};

use super::{Merged, Note, NoteKind};
use crate::git;

/// Appends the lines the template added; lines it removed are only reported.
pub fn merge_lines(path: &str, base: &str, current: &str, new: &str) -> Merged {
    let in_new: HashSet<&str> = new.lines().collect();
    let in_current: HashSet<&str> = current.lines().collect();
    let notes = base
        .lines()
        .filter(|line| {
            !line.trim().is_empty() && !in_new.contains(line) && in_current.contains(line)
        })
        .map(|line| Note {
            kind: NoteKind::Removed,
            path: path.to_owned(),
            detail: line.to_owned(),
        })
        .collect();

    let mut seen: HashSet<&str> = base.lines().chain(current.lines()).collect();
    let mut content = current.to_owned();
    for line in new.lines() {
        if !line.trim().is_empty() && seen.insert(line) {
            if !content.is_empty() && !content.ends_with('\n') {
                content.push('\n');
            }
            content.push_str(line);
            content.push('\n');
        }
    }
    Merged { content, notes }
}

/// 3-way merge of a whole file, with conflict markers where both sides changed.
pub fn merge_text(path: &str, base: &str, current: &str, new: &str) -> Result<Merged> {
    let dir = tempfile::tempdir()?;
    for (name, text) in [("base", base), ("current", current), ("new", new)] {
        std::fs::write(dir.path().join(name), text)?;
    }
    let (content, conflicts) =
        git::merge_file(dir.path()).with_context(|| format!("merging {path}"))?;
    let mut notes = Vec::new();
    if conflicts > 0 {
        notes.push(Note {
            kind: NoteKind::Conflict,
            path: path.to_owned(),
            detail: format!("{conflicts} conflict(s)"),
        });
    }
    Ok(Merged { content, notes })
}
