//! Line merge and whole-file merge.

use std::collections::HashSet;

use anyhow::{Context, Result};

use super::{Merged, Note, NoteKind};
use crate::git;

/// Adds the template's new lines where they don't override the project's rules (git uses the last
/// matching line); lines it removed are only reported.
#[must_use]
pub fn merge_lines(path: &str, base: &str, current: &str, new: &str) -> Merged {
    let in_new: HashSet<&str> = new.lines().collect();
    let in_current: HashSet<&str> = current.lines().collect();
    let mut notes: Vec<Note> = base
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

    let attributes = path.rsplit('/').next() == Some(".gitattributes");
    // The project line some new lines must go above: its first rule, or first negation.
    let lines: Vec<&str> = current.split_inclusive('\n').collect();
    let anchor = lines.iter().position(|line| {
        if attributes {
            line.split_whitespace()
                .next()
                .is_some_and(|word| !word.starts_with('#'))
        } else {
            line.starts_with('!')
        }
    });
    let mut at = anchor.unwrap_or(lines.len());
    // Don't split the project's comment from the line under it.
    while anchor.is_some() && at > 0 && lines[at - 1].starts_with('#') {
        at -= 1;
    }

    let mut seen: HashSet<&str> = base.lines().chain(current.lines()).collect();
    let (mut above, mut below) = (String::new(), String::new());
    // Comments wait here until a line of their group is added.
    let mut comments = Vec::new();
    let mut after_rule = false;
    for line in new.lines() {
        if line.trim().is_empty() {
            comments.clear();
            continue;
        }
        if line.starts_with('#') {
            if after_rule {
                comments.clear();
                after_rule = false;
            }
            comments.push(line);
            continue;
        }
        after_rule = true;
        if !seen.insert(line) {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let star = attributes && words[0] == "*";
        // shortcut: patterns are compared as text, not as globs; match them if a template rule
        // ever overlaps a differently spelled project rule.
        let overrides = attributes
            && !star
            && current.lines().any(|theirs| {
                let mut theirs = theirs.split_whitespace();
                theirs.next() == Some(words[0]) && !theirs.eq(words[1..].iter().copied())
            });
        if overrides {
            notes.push(Note {
                kind: NoteKind::Kept,
                path: path.to_owned(),
                detail: format!("{line}: not added, the project sets this pattern itself"),
            });
            continue;
        }
        let top = anchor.is_some() && (star || (!attributes && !line.starts_with('!')));
        let out = if top { &mut above } else { &mut below };
        for added in comments.drain(..).filter(|c| seen.insert(c)).chain([line]) {
            out.push_str(added);
            out.push('\n');
        }
    }

    let mut content = current.to_owned();
    if !above.is_empty() || !below.is_empty() {
        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        content.push_str(&below);
        content.insert_str(lines[..at].iter().map(|line| line.len()).sum(), &above);
    }
    Merged { content, notes }
}

/// 3-way merge of a whole file, with conflict markers where both sides changed.
///
/// # Errors
///
/// Fails if the temporary files cannot be written or `git merge-file` fails.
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
