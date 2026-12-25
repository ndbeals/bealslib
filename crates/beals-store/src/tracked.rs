//! What is remembered about one file.
//!
//! - `raw`: its bytes the last time they were read (`None` if it was missing). A failed read leaves them alone. A later
//!   save compares the file with them before it replaces it.
//! - `text`: those bytes as text, with line endings and the final newline normalised. All else compares and parses
//!   this, so a change to line endings alone is invisible.
//! - `look`: how the last look went.
//! - `good`: the value in use, which is the last good one. A broken or locked file never changes it. Only a file that
//!   is still missing after the retries resets it.

use beals_config::{Diagnostic, KeyPath, Parsed, Severity, Value, normalize};

use crate::files::Kind;

/// What one read of a file found.
pub(crate) enum Read {
    /// There's no such file (after the retries, if it was there before).
    Missing,
    Bytes(Vec<u8>),
    /// The file is there but couldn't be read, for example because another program locks it.
    Failed(String),
}

/// How the last look at a file went.
pub(crate) enum Look {
    Unseen,
    Missing,
    Good(Parsed<Value>),
    Broken(Vec<Diagnostic>),
    Unreadable(String),
}

/// The value in use, and the text it was read from.
pub(crate) struct Good {
    pub(crate) value: Value,
    pub(crate) text: String,
}

pub(crate) struct Tracked {
    kind: Kind,
    pub(crate) raw: Option<Vec<u8>>,
    pub(crate) text: Option<String>,
    pub(crate) look: Look,
    pub(crate) good: Option<Good>,
}

impl Tracked {
    pub(crate) fn new(kind: Kind) -> Self {
        Tracked {
            kind,
            raw: None,
            text: None,
            look: Look::Unseen,
            good: None,
        }
    }

    /// The file might be there: it was the last time it was read, or it couldn't be read.
    pub(crate) fn was_there(&self) -> bool {
        self.raw.is_some() || matches!(self.look, Look::Unreadable(_))
    }

    /// The file's text with its own line endings and byte order mark, which an edit has to keep.
    pub(crate) fn as_written(&self) -> Option<&str> {
        std::str::from_utf8(self.raw.as_deref()?).ok()
    }

    /// The file has an error or can't be read, so an edit mustn't write it.
    pub(crate) fn is_broken(&self) -> bool {
        matches!(self.look, Look::Broken(_) | Look::Unreadable(_))
    }

    /// Whether it's worth remembering a file that has no value of its own.
    pub(crate) fn is_worth_keeping(&self) -> bool {
        self.good.is_some() || !matches!(self.look, Look::Missing | Look::Unseen)
    }

    /// Takes in what a read found. Says whether the text changed, which doesn't count line endings and the final
    /// newline: those only change `raw`.
    pub(crate) fn observe(&mut self, read: Read) -> bool {
        let raw = match read {
            Read::Failed(message) => {
                self.look = Look::Unreadable(message);
                return false;
            }
            Read::Missing => {
                self.text = None;
                self.look = Look::Missing;
                return self.raw.take().is_some();
            }
            Read::Bytes(raw) => raw,
        };
        let is_parsed = matches!(self.look, Look::Good(_) | Look::Broken(_));
        if is_parsed && self.raw.as_deref() == Some(raw.as_slice()) {
            return false;
        }
        let decoded = std::str::from_utf8(&raw).map(|text| normalize(text).into_owned());
        let is_changed = match (&self.text, decoded.as_ref().ok()) {
            (Some(old), Some(new)) => old != new,
            (None, None) => self.raw.as_deref() != Some(raw.as_slice()),
            _ => true,
        };
        if !is_parsed || is_changed {
            self.look = match &decoded {
                Err(e) => Look::Broken(vec![not_utf8(&raw, e.valid_up_to())]),
                Ok(text) => match (self.kind.read)(text) {
                    Ok(parsed) => Look::Good(parsed),
                    Err(diagnostics) => Look::Broken(diagnostics),
                },
            };
            self.text = decoded.ok();
        }
        self.raw = Some(raw);
        is_changed
    }

    /// Makes the last look the value in use, if it was good or the file is missing.
    pub(crate) fn apply(&mut self) {
        match &self.look {
            Look::Good(parsed) => {
                self.good = Some(Good {
                    value: parsed.value.clone(),
                    text: self.text.clone().unwrap_or_default(),
                });
            }
            Look::Missing => self.good = None,
            Look::Unseen | Look::Broken(_) | Look::Unreadable(_) => {}
        }
    }

    /// What the last look says is wrong, by line.
    pub(crate) fn diagnostics(&self) -> Vec<Diagnostic> {
        let mut diagnostics = match &self.look {
            Look::Good(parsed) => parsed.problems.clone(),
            Look::Broken(diagnostics) => diagnostics.clone(),
            Look::Unreadable(message) => {
                vec![error_at(
                    1,
                    1,
                    format!("the file couldn't be read: {message}"),
                )]
            }
            Look::Unseen | Look::Missing => Vec::new(),
        };
        diagnostics.sort_by_key(|d| (d.line, d.column));
        diagnostics
    }
}

/// The error for bytes that aren't UTF-8, where the first wrong byte is.
fn not_utf8(raw: &[u8], valid_up_to: usize) -> Diagnostic {
    let valid = std::str::from_utf8(&raw[..valid_up_to]).unwrap_or_default();
    let valid = valid.strip_prefix('\u{feff}').unwrap_or(valid);
    let line = valid.matches('\n').count() + 1;
    let column = valid.chars().rev().take_while(|&c| c != '\n').count() + 1;
    error_at(line, column, "the file isn't valid UTF-8 text".to_owned())
}

fn error_at(line: usize, column: usize, message: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Error,
        line: u32::try_from(line).unwrap_or(u32::MAX),
        column: u32::try_from(column).unwrap_or(u32::MAX),
        path: KeyPath::default(),
        message,
    }
}
