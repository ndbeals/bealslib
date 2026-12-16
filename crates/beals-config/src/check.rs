//! Finding where a value is in a file's text.

use std::ops::Range;

use crate::diagnostic::line_and_column;
use crate::{KeyPath, Node, NodeKind, Seg, normalize};

/// Follows `path` through `root`, as far as it goes: the span of the value, or of the nearest
/// parent that's there.
fn resolve(root: &Node, path: &KeyPath) -> Range<usize> {
    let mut node = root;
    for seg in &path.0 {
        let next = match (seg, &node.kind) {
            (Seg::Key(name), NodeKind::Table(entries)) => entries
                .iter()
                .find(|(key, _)| key.name == *name)
                .map(|(_, value)| value),
            (Seg::Index(i), NodeKind::List(items)) => items.get(*i),
            _ => None,
        };
        let Some(next) = next else {
            break;
        };
        node = next;
    }
    node.span.clone()
}

/// The line and column of the value at `path` in `text`, or of its nearest parent that's there if
/// part of the path is missing, or `(1, 1)` if the text isn't TOML.
#[must_use]
pub fn locate(text: &str, path: &KeyPath) -> (u32, u32) {
    let text = &*normalize(text);
    let Ok(root) = Node::parse(text) else {
        return (1, 1);
    };
    line_and_column(text, resolve(&root, path).start)
}
