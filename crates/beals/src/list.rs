//! The table of templates that `apply`, `apply list` and `apply --help` print.

use crate::table::render;
use crate::template::Template;

/// One row per template, sorted by name: a header, then the name and description in columns padded
/// to the longest name plus two spaces. Every line ends in a newline.
#[must_use]
pub fn table(templates: &[Template]) -> String {
    render(
        templates
            .iter()
            .map(|t| (t.name.as_str(), t.description.as_str()))
            .collect(),
    )
}
