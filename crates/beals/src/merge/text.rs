//! Line merge and whole-file merge.

use std::collections::HashSet;

use anyhow::{Context, Result};

use gix_merge::blob::Resolution;
use gix_merge::blob::builtin_driver;
use gix_merge::blob::builtin_driver::text::{Conflict as Keep, ConflictStyle, Labels, Options};

use super::{Choice, Conflict, Decisions, Merged, Note, NoteKind, What};

/// Adds the template's new lines where they don't override the project's rules (git uses the last
/// matching line): in `.gitattributes` above every project rule that isn't for all files (`*`).
/// Lines it removed are only reported.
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
    // The template has a blank line before what comes next: a group starts.
    let mut gap = false;
    // Where the other new lines go: at the end, but attributes right under the project's last rule
    // for all files, so its more specific rules still win.
    let low = if attributes {
        let all = lines
            .iter()
            .rposition(|line| line.split_whitespace().next() == Some("*"));
        all.map_or(at, |all| all + 1)
    } else {
        lines.len()
    };
    // Whether a group added there has something before it.
    let follows = lines[..low]
        .last()
        .is_some_and(|line| !line.trim().is_empty());
    for line in new.lines() {
        if line.trim().is_empty() {
            comments.clear();
            gap = true;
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
        // A rule the project has already takes the group's blank line with it: what is added under
        // it belongs to that group.
        if !seen.insert(line) {
            gap = false;
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let star = attributes && words[0] == "*";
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
        // Groups keep a blank line between them, but none at the very start.
        if gap && (!out.is_empty() || (!top && follows)) {
            out.push('\n');
        }
        gap = false;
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
        // An offset past the end: the last line had no line break before the one just added.
        let offset = |line: usize| match line == lines.len() {
            true => content.len(),
            false => lines[..line].iter().map(|line| line.len()).sum(),
        };
        let (at, low) = (offset(at), offset(low));
        content.insert_str(low, &below);
        content.insert_str(at, &above);
    }
    Merged {
        content,
        notes,
        conflicts: Vec::new(),
    }
}

/// 3-way merge of a whole file, with conflict markers where both sides changed and nothing in
/// `decisions` settles it. A hunk's id is `path#n`, `n` counting the file's conflicts from 0.
///
/// # Errors
///
/// Fails if the merged text is not UTF-8, which cannot happen for UTF-8 input.
pub fn merge_text(
    path: &str,
    base: &str,
    current: &str,
    new: &str,
    decisions: &Decisions,
) -> Result<Merged> {
    let (content, resolution) = run(path, base, current, new, Keep::default())?;
    if resolution != Resolution::Conflict {
        return Ok(Merged {
            content,
            notes: Vec::new(),
            conflicts: Vec::new(),
        });
    }
    // Without the structure (a line of 255 or more marker characters leaves no marker size that
    // cannot be mistaken for a line of the file) the plain merge stands, markers and all.
    let chunks = chunks(path, base, current, new).unwrap_or_default();
    let conflicts: Vec<Conflict> = chunks
        .iter()
        .filter_map(|chunk| match chunk {
            Chunk::Conflict {
                base,
                yours,
                template,
            } => Some((base, yours, template)),
            Chunk::Clean(_) => None,
        })
        .enumerate()
        .map(|(n, (base, yours, template))| Conflict {
            id: format!("{path}#{n}"),
            path: path.to_owned(),
            what: What::Hunk {
                base: base.clone(),
                yours: yours.clone(),
                template: template.clone(),
            },
        })
        .collect();
    let choice = |id: &str| decisions.get(id).copied().unwrap_or(Choice::Leave);
    let left = conflicts
        .iter()
        .filter(|c| choice(&c.id) == Choice::Leave)
        .count();
    // With nothing settled the text is exactly what the plain merge wrote.
    let content = if left == conflicts.len() {
        content
    } else {
        render(path, &chunks, &choice)
    };
    let mut notes = Vec::new();
    let count = if conflicts.is_empty() {
        content
            .lines()
            .filter(|l| l.starts_with("<<<<<<< yours"))
            .count()
            .max(1)
    } else {
        left
    };
    if count > 0 {
        notes.push(Note {
            kind: NoteKind::Conflict,
            path: path.to_owned(),
            detail: format!("{count} conflict(s)"),
        });
    }
    Ok(Merged {
        content,
        notes,
        conflicts,
    })
}

/// One run of the text driver, with the conflicts kept as `keep` says.
fn run(
    path: &str,
    base: &str,
    current: &str,
    new: &str,
    keep: Keep,
) -> Result<(String, Resolution)> {
    let mut out = Vec::new();
    let mut input = gix::diff::blob::InternedInput::default();
    let labels = Labels {
        ancestor: Some("base".into()),
        current: Some("yours".into()),
        other: Some("template".into()),
    };
    let resolution = builtin_driver::text(
        &mut out,
        &mut input,
        labels,
        current.as_bytes(),
        base.as_bytes(),
        new.as_bytes(),
        // The default options keep conflicts as git's `merge` style markers, whatever the user's git
        // config says.
        Options {
            conflict: keep,
            ..Options::default()
        },
    );
    let content = String::from_utf8(out).with_context(|| format!("merging {path}"))?;
    Ok((content, resolution))
}

enum Chunk {
    Clean(String),
    Conflict {
        base: String,
        yours: String,
        template: String,
    },
}

/// The merge as clean text and conflicts. Run again with the base shown and with markers longer than
/// any run of marker characters in the inputs, so no line of the file can be taken for a marker.
fn chunks(path: &str, base: &str, current: &str, new: &str) -> Result<Vec<Chunk>> {
    let longest = [base, current, new]
        .iter()
        .flat_map(|text| text.lines())
        .map(|line| {
            let first = line.chars().next().filter(|c| "<=|>".contains(*c));
            first.map_or(0, |c| line.chars().take_while(|&d| d == c).count())
        })
        .max()
        .unwrap_or(0);
    let size = u8::try_from((longest + 1).max(7))
        .context("a line of marker characters is too long to merge")?;
    let size = std::num::NonZeroU8::new(size).expect("at least 7");
    let keep = Keep::Keep {
        style: ConflictStyle::ZealousDiff3,
        marker_size: size,
    };
    let (text, _) = run(path, base, current, new, keep)?;
    let n = usize::from(size.get());
    let marker = |c: &str, label: &str| format!("{}{label}", c.repeat(n));
    let (start, middle, sep, end) = (
        marker("<", " yours"),
        marker("|", " base"),
        marker("=", ""),
        marker(">", " template"),
    );

    let mut chunks = Vec::new();
    let mut clean = String::new();
    // 0 clean, 1 yours, 2 base, 3 template
    let mut state = 0;
    let (mut yours, mut original, mut template) = (String::new(), String::new(), String::new());
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches('\n');
        match state {
            0 if bare == start => {
                chunks.push(Chunk::Clean(std::mem::take(&mut clean)));
                state = 1;
            }
            1 if bare == middle => state = 2,
            1 | 2 if bare == sep => state = 3,
            3 if bare == end => {
                chunks.push(Chunk::Conflict {
                    base: std::mem::take(&mut original),
                    yours: std::mem::take(&mut yours),
                    template: std::mem::take(&mut template),
                });
                state = 0;
            }
            0 => clean.push_str(line),
            1 => yours.push_str(line),
            2 => original.push_str(line),
            _ => template.push_str(line),
        }
    }
    chunks.push(Chunk::Clean(clean));
    // The driver ends a side's last line with a newline before the next marker even where the file
    // does not: take it off again for a conflict at the end of the file.
    if let [
        ..,
        Chunk::Conflict {
            base: b,
            yours: y,
            template: t,
        },
        Chunk::Clean(tail),
    ] = chunks.as_mut_slice()
        && tail.is_empty()
    {
        for (side, source) in [(b, base), (y, current), (t, new)] {
            if !source.ends_with('\n') && side.ends_with('\n') {
                side.pop();
            }
        }
    }
    Ok(chunks)
}

/// The file with each conflict as `choice` says; `Leave` is the plain `merge` marker style.
fn render(path: &str, chunks: &[Chunk], choice: &dyn Fn(&str) -> Choice) -> String {
    let line = |text: &str| {
        if text.ends_with('\n') {
            text.to_owned()
        } else {
            format!("{text}\n")
        }
    };
    let mut out = String::new();
    let mut hunk = 0;
    for chunk in chunks {
        match chunk {
            Chunk::Clean(text) => out.push_str(text),
            Chunk::Conflict {
                yours, template, ..
            } => {
                match choice(&format!("{path}#{hunk}")) {
                    Choice::Yours => out.push_str(yours),
                    Choice::Template => out.push_str(template),
                    Choice::Both => {
                        out.push_str(&line(yours));
                        out.push_str(template);
                    }
                    Choice::Leave => {
                        out.push_str("<<<<<<< yours\n");
                        out.push_str(&line(yours));
                        out.push_str("=======\n");
                        out.push_str(&line(template));
                        out.push_str(">>>>>>> template\n");
                    }
                }
                hunk += 1;
            }
        }
    }
    out
}
